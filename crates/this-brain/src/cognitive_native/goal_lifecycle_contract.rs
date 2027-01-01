//! Test-only structural admission over the native journal. These constructors
//! exercise a synthetic host scope; no authenticated host, authority, language
//! adapter, external action or new storage is supplied by this witness.
use super::*;

pub(super) const SCHEMA: &str = "goal-lifecycle/1";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Identity {
    pub scope: String,
    pub owner: String,
    pub creation: String,
    pub root: String,
}
fn id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.trim() == s && !s.chars().any(char::is_control)
}
impl Identity {
    pub(super) fn new(scope: &str, owner: &str, creation: &str) -> Result<Self> {
        if !id(scope) || !id(owner) || !id(creation) {
            return Err("invalid synthetic goal identity".into());
        }
        let root = hash(&(SCHEMA, scope, owner, creation))?;
        Ok(Self {
            scope: scope.into(),
            owner: owner.into(),
            creation: creation.into(),
            root,
        })
    }
    fn validate(&self) -> Result<()> {
        if *self != Self::new(&self.scope, &self.owner, &self.creation)? {
            return Err("goal root identity mismatch".into());
        }
        Ok(())
    }
    pub(super) fn key(&self) -> String {
        // Root is already domain-separated and binds the scope and owner.
        format!("goal/{}", self.root)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Change {
    Create { contract: String },
    Revise { contract: String },
    Pending { question: String },
    Declined { pending: String },
    ClosedLocal,
    ReopenLocal,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Transition {
    pub schema: String,
    pub identity: Identity,
    // This is a source identifier supplied by a synthetic test host, not an
    // authentication assertion and not an execution Accord.
    pub source: String,
    pub base_version: u32,
    pub prior: Option<String>,
    pub change: Change,
    // Optional only for the existing abstract synthetic cases. The new
    // selected-act source namespace always requires its replayable witness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<Box<act_dispatch::NativeGoalEvidence>>,
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub(super) enum Phase {
    Open,
    Pending { digest: String, question: String },
    ClosedLocal,
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub(super) struct State {
    pub identity: Identity,
    pub head: String,
    pub version: u32,
    pub contract: String,
    pub phase: Phase,
    // Replay evidence belongs to this transient projection only. Never persisted
    // beside the journal; no second authority or state store.
    pub sources: BTreeSet<String>,
}

fn valid_text(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 1024
}

/// The same reducer is used on a journal prefix or a sealed goal index closure.
/// Unrelated records never carry an implicit closure. Missing history returns
/// None (Unknown), a partial transition chain returns Err, never a closed goal.
pub(super) fn replay<'a>(
    records: impl IntoIterator<Item = &'a Record>,
    key: &str,
) -> Result<Option<State>> {
    let records = records.into_iter().collect::<Vec<_>>();
    let mut state = None;
    for (i, r) in records.iter().enumerate() {
        let Event::GoalLifecycleV1 { transition } = &r.body else {
            continue;
        };
        if transition.identity.key() == key {
            check_selected(&records[..i], transition)?;
            advance(&mut state, transition, &r.digest)?;
        }
    }
    Ok(state)
}
fn advance(state: &mut Option<State>, t: &Transition, digest: &str) -> Result<()> {
    t.identity.validate()?;
    if t.schema != SCHEMA || !id(&t.source) {
        return Err("unsupported goal schema or source".into());
    }
    if let Change::Create { contract } = &t.change {
        if state.is_some() || t.base_version != 0 || t.prior.is_some() || !valid_text(contract) {
            return Err("goal create conflicts with existing history".into());
        }
        *state = Some(State {
            identity: t.identity.clone(),
            head: digest.into(),
            version: 1,
            contract: contract.clone(),
            phase: Phase::Open,
            sources: BTreeSet::from([t.source.clone()]),
        });
        return Ok(());
    }
    let old = state.as_ref().ok_or("unknown goal: missing create")?;
    if old
        .sources
        .iter()
        .any(|source| source.starts_with(NATIVE_SOURCE))
        && t.selected.is_none()
    {
        return Err("native goal requires a new selected transition proof".into());
    }
    if old.identity != t.identity
        || t.base_version != old.version
        || t.prior.as_deref() != Some(old.head.as_str())
        || old.sources.contains(&t.source)
    {
        return Err("stale goal, wrong identity or repeated source".into());
    }
    let mut next = old.clone();
    match &t.change {
        Change::Revise { contract }
            if !matches!(old.phase, Phase::ClosedLocal) && valid_text(contract) =>
        {
            next.contract = contract.clone();
            next.version = old.version.checked_add(1).ok_or("goal revision overflow")?;
            next.phase = Phase::Open;
        }
        Change::Pending { question }
            if matches!(old.phase, Phase::Open) && valid_text(question) =>
        {
            next.phase = Phase::Pending {
                digest: digest.into(),
                question: question.clone(),
            };
        }
        Change::Declined { pending } if matches!(&old.phase, Phase::Pending{digest,..} if digest == pending) =>
        {
            next.phase = Phase::Open;
        }
        Change::ClosedLocal if !matches!(old.phase, Phase::ClosedLocal) => {
            next.phase = Phase::ClosedLocal;
        }
        Change::ReopenLocal if matches!(old.phase, Phase::ClosedLocal) => {
            next.phase = Phase::Open;
        }
        _ => return Err("goal transition not eligible for phase".into()),
    }
    next.head = digest.into();
    next.sources.insert(t.source.clone());
    *state = Some(next);
    Ok(())
}
pub(super) fn validate<'a>(
    before: impl IntoIterator<Item = &'a Record>,
    current: &Record,
) -> Result<()> {
    let Event::GoalLifecycleV1 { transition } = &current.body else {
        return Err("not a lifecycle record".into());
    };
    let before = before.into_iter().collect::<Vec<_>>();
    let mut state = replay(before.iter().copied(), &transition.identity.key())?;
    check_selected(&before, transition)?;
    advance(&mut state, transition, &current.digest)
}

const NATIVE_SOURCE: &str = "native-selected-goal/1:";

/// Create a candidate, not an admitted event. Only the shared journal
/// validator below can certify the exact selected source before append.
pub(super) fn from_selected(selected: act_dispatch::NativeGoalEvidence) -> Result<Transition> {
    Ok(Transition {
        schema: SCHEMA.into(),
        identity: Identity::new(&selected.scope, &selected.owner, &selected.creation)?,
        source: format!("{NATIVE_SOURCE}{}", hash(&selected)?),
        base_version: 0,
        prior: None,
        change: Change::Create {
            contract: selected.contract.clone(),
        },
        selected: Some(Box::new(selected)),
    })
}
fn check_selected(before: &[&Record], t: &Transition) -> Result<()> {
    let Some(e) = t.selected.as_deref() else {
        return if t.source.starts_with(NATIVE_SOURCE) {
            Err("native selected source requires evidence".into())
        } else {
            Ok(())
        };
    };
    if e.authority
        || e.origin != "synthetic_host"
        || e.actor != "interlocutor"
        || &from_selected(e.clone())? != t
    {
        return Err("unsupported or altered selected transition".into());
    }
    let i = before
        .iter()
        .position(|r| r.digest == e.episode)
        .ok_or("selected source closure missing: UNKNOWN")?;
    // Only sibling goals from this same selected multi-act may follow the
    // source Episode before this creation. No stale turn is admitted.
    if before[i + 1..].iter().any(|r| {
        !matches!(&r.body,Event::GoalLifecycleV1{transition}
        if transition.selected.as_ref().is_some_and(|s| s.episode == e.episode))
    }) {
        return Err("selected source is stale".into());
    }
    let records = before[..=i]
        .iter()
        .map(|r| (**r).clone())
        .collect::<Vec<_>>();
    let actual = act_dispatch::native_goal_evidence(&records, &e.episode, &e.scope, &e.owner)?;
    if !actual.contains(e) {
        return Err("selected proof, span or source digest mismatch".into());
    }
    Ok(())
}

/// Native selected multi-act is one batch: validate the entire exact cover
/// before the journal is accepted. An old standalone Episode remains legacy;
/// this never manufactures a transition retroactively.
pub(super) fn validate_batches(records: &[Record]) -> Result<()> {
    let episodes = records
        .iter()
        .filter_map(|r| match &r.body {
            Event::GoalLifecycleV1 { transition } => {
                transition.selected.as_ref().map(|e| e.episode.as_str())
            }
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    for episode in episodes {
        let i = records
            .iter()
            .position(|r| r.digest == episode)
            .ok_or("source episode missing")?;
        let actual = records[i + 1..]
            .iter()
            .map_while(|r| match &r.body {
                Event::GoalLifecycleV1 { transition } => transition
                    .selected
                    .as_deref()
                    .filter(|e| e.episode == episode),
                _ => None,
            })
            .collect::<Vec<_>>();
        let first = actual
            .first()
            .ok_or("selected multi-act source is not adjacent")?;
        let expected = act_dispatch::native_goal_evidence(
            &records[..=i],
            episode,
            &first.scope,
            &first.owner,
        )?;
        if actual.len() != expected.len() || !actual.iter().zip(&expected).all(|(a, b)| *a == b) {
            return Err("partial, reordered or mixed selected multi-act batch".into());
        }
    }
    Ok(())
}

/// Pure inspection of actual history, not a guessed capability or authority.
pub(super) fn inspect(records: &[Record]) -> Result<Vec<State>> {
    validate_batches(records)?;
    let keys = records
        .iter()
        .filter_map(|r| match &r.body {
            Event::GoalLifecycleV1 { transition } => Some(transition.identity.key()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    keys.iter()
        .map(|key| replay(records, key)?.ok_or("missing goal history".into()))
        .collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    fn append(records: &mut Vec<Record>, transition: Transition) -> Result<()> {
        let mut candidate = records.clone();
        super::super::append(&mut candidate, Event::GoalLifecycleV1 { transition })?;
        verify(&candidate)?;
        *records = candidate;
        Ok(())
    }
    pub(in super::super) fn command(
        identity: &Identity,
        state: Option<&State>,
        source: &str,
        change: Change,
    ) -> Transition {
        Transition {
            schema: SCHEMA.into(),
            identity: identity.clone(),
            source: source.into(),
            base_version: state.map_or(0, |s| s.version),
            prior: state.map(|s| s.head.clone()),
            change,
            selected: None,
        }
    }
    #[test]
    fn native_store_keeps_two_goals_stable_and_closure_is_not_a_fact() {
        let a = Identity::new("synthetic-scope", "owner", "first").unwrap();
        let b = Identity::new("synthetic-scope", "owner", "second").unwrap();
        let mut r = Vec::new();
        append(
            &mut r,
            command(
                &a,
                None,
                "m1",
                Change::Create {
                    contract: "Restore a clock".into(),
                },
            ),
        )
        .unwrap();
        append(
            &mut r,
            command(
                &b,
                None,
                "m2",
                Change::Create {
                    contract: "Create a garden".into(),
                },
            ),
        )
        .unwrap();
        let a1 = replay(&r, &a.key()).unwrap().unwrap();
        let b1 = replay(&r, &b.key()).unwrap().unwrap();
        append(
            &mut r,
            command(
                &a,
                Some(&a1),
                "m3",
                Change::Pending {
                    question: "Which reference?".into(),
                },
            ),
        )
        .unwrap();
        let pending = replay(&r, &a.key()).unwrap().unwrap();
        let stale = command(&a, Some(&a1), "m4", Change::ClosedLocal);
        let before = r.clone();
        assert!(append(&mut r, stale).is_err());
        assert_eq!(r, before);
        let mut wrong_schema = command(&a, Some(&pending), "m4-new", Change::ClosedLocal);
        wrong_schema.schema = "goal-lifecycle/2".into();
        assert!(append(&mut r, wrong_schema).is_err());
        let mut wrong_root = command(&a, Some(&pending), "m4-other", Change::ClosedLocal);
        wrong_root.identity.owner = "other".into();
        assert!(append(&mut r, wrong_root).is_err());
        let reused = command(&a, Some(&pending), "m3", Change::ClosedLocal);
        assert!(append(&mut r, reused).is_err());
        assert_eq!(r, before);
        append(
            &mut r,
            command(
                &a,
                Some(&pending),
                "m5",
                Change::Revise {
                    contract: "Restore the dial".into(),
                },
            ),
        )
        .unwrap();
        let a2 = replay(&r, &a.key()).unwrap().unwrap();
        assert_eq!(a2.version, 2);
        assert!(matches!(a2.phase, Phase::Open));
        let stale_pending = command(
            &a,
            Some(&a2),
            "m6",
            Change::Declined {
                pending: pending.head,
            },
        );
        assert!(append(&mut r, stale_pending).is_err());
        append(&mut r, command(&a, Some(&a2), "m7", Change::ClosedLocal)).unwrap();
        let closed = replay(&r, &a.key()).unwrap().unwrap();
        assert!(matches!(closed.phase, Phase::ClosedLocal));
        assert_eq!(replay(&r, &b.key()).unwrap().unwrap(), b1);
        assert!(Memory::replay(&r).obs.is_empty());
        let view = super::super::turn(&json!({"op":"inspect","records":r})).unwrap();
        assert_eq!(
            view["goal_lifecycle_witness"]["states"],
            json!(inspect(&r).unwrap())
        );
        assert_eq!(view["goal_lifecycle_witness"]["authority"], false);
        assert!(
            r.iter()
                .all(|x| !matches!(x.body, Event::Observation { .. }))
        );
        let wrong = Identity::new("other-scope", "owner", "first").unwrap();
        assert!(replay(&r, &wrong.key()).unwrap().is_none());
        let serialized = serde_json::to_vec(&r).unwrap();
        let reopened: Vec<Record> = serde_json::from_slice(&serialized).unwrap();
        verify(&reopened).unwrap();
        assert_eq!(inspect(&reopened).unwrap(), inspect(&r).unwrap());
        append(
            &mut r,
            command(&a, Some(&closed), "m8", Change::ReopenLocal),
        )
        .unwrap();
        let open = replay(&r, &a.key()).unwrap().unwrap();
        assert_eq!(open.identity, a);
        assert_eq!(open.version, 2);
        assert!(matches!(open.phase, Phase::Open));
        assert!(replay(&r[2..], &a.key()).is_err());
    }
    #[test]
    fn pending_close_reopen_requires_fresh_head_even_at_same_version() {
        let a = Identity::new("scope", "owner", "a").unwrap();
        let b = Identity::new("scope", "owner", "b").unwrap();
        let mut r = Vec::new();
        // One message can contain independent acts; a shared source id is
        // never sufficient authority to modify another goal.
        append(
            &mut r,
            command(
                &a,
                None,
                "same-message",
                Change::Create {
                    contract: "A".into(),
                },
            ),
        )
        .unwrap();
        append(
            &mut r,
            command(
                &b,
                None,
                "same-message",
                Change::Create {
                    contract: "B".into(),
                },
            ),
        )
        .unwrap();
        let a1 = replay(&r, &a.key()).unwrap().unwrap();
        let b1 = replay(&r, &b.key()).unwrap().unwrap();
        append(
            &mut r,
            command(
                &a,
                Some(&a1),
                "ask",
                Change::Pending {
                    question: "Which reference?".into(),
                },
            ),
        )
        .unwrap();
        let pending = replay(&r, &a.key()).unwrap().unwrap();
        let cross = command(&b, Some(&pending), "close-other", Change::ClosedLocal);
        assert!(append(&mut r, cross).is_err());
        let before = r.clone();
        let mut wrong_version = command(&a, Some(&pending), "wrong-version", Change::ClosedLocal);
        wrong_version.base_version += 1;
        assert!(append(&mut r, wrong_version).is_err());
        assert_eq!(r, before);
        append(
            &mut r,
            command(&a, Some(&pending), "close", Change::ClosedLocal),
        )
        .unwrap();
        let closed = replay(&r, &a.key()).unwrap().unwrap();
        assert_eq!(closed.version, pending.version);
        assert!(matches!(closed.phase, Phase::ClosedLocal));
        let stale_pending = Change::Declined {
            pending: pending.head.clone(),
        };
        assert!(
            append(
                &mut r,
                command(&a, Some(&closed), "decline-closed", stale_pending.clone())
            )
            .is_err()
        );
        append(
            &mut r,
            command(&a, Some(&closed), "reopen", Change::ReopenLocal),
        )
        .unwrap();
        let open = replay(&r, &a.key()).unwrap().unwrap();
        assert_eq!(open.version, pending.version);
        assert!(matches!(open.phase, Phase::Open));
        assert!(
            append(
                &mut r,
                command(&a, Some(&open), "decline-reopened", stale_pending)
            )
            .is_err()
        );
        assert!(
            append(
                &mut r,
                command(&a, Some(&pending), "stale-head", Change::ClosedLocal)
            )
            .is_err()
        );
        assert_eq!(replay(&r, &b.key()).unwrap().unwrap(), b1);
        assert!(Memory::replay(&r).obs.is_empty());
    }
    #[test]
    fn actual_native_selected_coverage_binds_raw_source_and_atomic_goal_batch() {
        let mut view = super::super::turn(&json!({"op":"inspect","records":[]})).unwrap();
        view=super::super::turn(&json!({"op":"turn","text":"Salut","records":view["records"],"actual_graph":view["graph"],"require_graph":true})).unwrap();
        let raw =
            "Bonjour, ça va et toi ? Je veux concevoir un pupitre. Je veux fabriquer un tabouret.";
        let reply=super::super::turn(&json!({"op":"turn","text":raw,"records":view["records"],"actual_graph":view["graph"],"require_graph":true})).unwrap();
        assert_eq!(reply["act"], "multi_goal_dispatch", "{reply}");
        assert!(reply["tool_request"].is_null());
        let prefix: Vec<Record> = serde_json::from_value(reply["records"].clone()).unwrap();
        verify(&prefix).unwrap();
        let episode = prefix.last().unwrap().digest.clone();
        let evidence =
            act_dispatch::native_goal_evidence(&prefix, &episode, "synthetic-selected", "owner")
                .unwrap();
        assert_eq!(evidence.len(), 2);
        for e in &evidence {
            assert_eq!(raw.get(e.byte_start..e.byte_end), Some(e.source.as_str()));
            assert!(e.byte_start > "Bonjour".len());
            assert_eq!(e.raw_digest, hash(&raw).unwrap());
            assert_eq!(e.actor, "interlocutor");
            assert!(!e.authority);
        }
        let transitions = evidence
            .iter()
            .cloned()
            .map(from_selected)
            .collect::<Result<Vec<_>>>()
            .unwrap();
        assert_ne!(transitions[0].identity.root, transitions[1].identity.root);
        // Entire selection admits or none; no partial outcome may be published.
        let mut partial = prefix.clone();
        super::super::append(
            &mut partial,
            Event::GoalLifecycleV1 {
                transition: transitions[0].clone(),
            },
        )
        .unwrap();
        assert!(verify(&partial).is_err());
        let mut full = prefix.clone();
        for transition in &transitions {
            super::super::append(
                &mut full,
                Event::GoalLifecycleV1 {
                    transition: transition.clone(),
                },
            )
            .unwrap();
        }
        verify(&full).unwrap();
        let states = inspect(&full).unwrap();
        assert_eq!(states.len(), 2);
        assert!(
            states
                .iter()
                .all(|s| s.version == 1 && matches!(s.phase, Phase::Open))
        );
        assert!(Memory::replay(&full).obs.is_empty());
        let target = replay(&full, &transitions[0].identity.key())
            .unwrap()
            .unwrap();
        let mut no_selected = full.clone();
        super::super::append(
            &mut no_selected,
            Event::GoalLifecycleV1 {
                transition: command(
                    &target.identity,
                    Some(&target),
                    "not-real-proof",
                    Change::ClosedLocal,
                ),
            },
        )
        .unwrap();
        assert!(verify(&no_selected).is_err());
        let mut mixed = prefix.clone();
        let mut other = evidence[1].clone();
        other.owner = "another-synthetic-owner".into();
        for transition in [transitions[0].clone(), from_selected(other).unwrap()] {
            super::super::append(&mut mixed, Event::GoalLifecycleV1 { transition }).unwrap();
        }
        assert!(verify(&mixed).is_err());

        // Re-hash every mutated candidate; neither a fresh digest nor the native
        // reply text proves authority or validity of a different span/receipt.
        for bad in [
            {
                let mut e = evidence[0].clone();
                e.byte_start += 1;
                e
            },
            {
                let mut e = evidence[0].clone();
                e.actor = "local_persona".into();
                e
            },
            {
                let mut e = evidence[0].clone();
                e.authority = true;
                e
            },
            {
                let mut e = evidence[0].clone();
                e.plan_digest = "wrong".into();
                e
            },
            {
                let mut e = evidence[0].clone();
                e.receipt_digest = "wrong".into();
                e
            },
            {
                let mut e = evidence[0].clone();
                e.prefix = "wrong".into();
                e
            },
            {
                let mut e = evidence[0].clone();
                e.raw_digest = "wrong".into();
                e
            },
            {
                let mut e = evidence[0].clone();
                e.selected_id = evidence[1].selected_id;
                e
            },
        ] {
            let t = from_selected(bad).unwrap();
            let mut r = prefix.clone();
            super::super::append(&mut r, Event::GoalLifecycleV1 { transition: t }).unwrap();
            super::super::append(
                &mut r,
                Event::GoalLifecycleV1 {
                    transition: transitions[1].clone(),
                },
            )
            .unwrap();
            assert!(verify(&r).is_err());
        }
        for order in [[1usize, 0], [0, 0]] {
            let mut r = prefix.clone();
            for id in order {
                super::super::append(
                    &mut r,
                    Event::GoalLifecycleV1 {
                        transition: transitions[id].clone(),
                    },
                )
                .unwrap();
            }
            assert!(verify(&r).is_err());
        }
        let mut stale = prefix.clone();
        super::super::append(
            &mut stale,
            Event::Episode {
                input: "Salut".into(),
                act: "greeting".into(),
                output: "Salut.".into(),
                focus: None,
            },
        )
        .unwrap();
        for transition in &transitions {
            super::super::append(
                &mut stale,
                Event::GoalLifecycleV1 {
                    transition: transition.clone(),
                },
            )
            .unwrap();
        }
        assert!(verify(&stale).is_err());
        // A projected lifecycle-only capsule cannot reprove source and complete cover.
        assert!(replay(&full[prefix.len()..], &transitions[0].identity.key()).is_err());
    }
}
