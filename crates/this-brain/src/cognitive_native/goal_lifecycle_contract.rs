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
    let mut state = None;
    for r in records {
        let Event::GoalLifecycleV1 { transition } = &r.body else {
            continue;
        };
        if transition.identity.key() == key {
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
    let mut state = replay(before, &transition.identity.key())?;
    advance(&mut state, transition, &current.digest)
}

/// Pure inspection of actual history, not a guessed capability or authority.
pub(super) fn inspect(records: &[Record]) -> Result<Vec<State>> {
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
}
