//! Bounded discourse lenses over the authenticated journal. Fragments are
//! derived from speaker turns. They are never appended as ground truth.
use super::*;
mod activities;
mod choose;
mod entities;
mod fragments;
pub(in crate::cognitive_native) use fragments::{compose_fragments, withhold};
mod experience;
mod open;
pub(in crate::cognitive_native) use open::{compete, relate};
mod reference;
pub(in crate::cognitive_native) use reference::resolve;
mod dialogue;
mod links;
mod memory;
mod pending;
#[cfg(any(test, feature = "lab-durable-context", feature = "lab-archive-worker"))]
pub(in crate::cognitive_native) use pending::dependencies;
pub(in crate::cognitive_native) use pending::{Reading, reading_from};
mod tasks;
type Slots = BTreeMap<&'static str, String>;

#[derive(Clone, Debug)]
struct Turn {
    text: String,
    n: String,
    question: bool,
    id: String,
    act: String,
    operation: String,
    parent: String,
    target: Option<String>,
    predecessor: Option<String>,
    key: Option<String>,
    domain: Vec<reference::Binding>,
    clauses: Vec<String>,
    terms: BTreeSet<String>,
}
impl Turn {
    fn has(&self, tokens: &[&str]) -> bool {
        tokens.iter().any(|token| {
            !token.is_empty()
                && self.n.match_indices(token).any(|(i, _)| {
                    (i == 0 || self.n.as_bytes()[i - 1] == b' ')
                        && self
                            .n
                            .as_bytes()
                            .get(i + token.len())
                            .is_none_or(|&b| b == b' ')
                })
        })
    }
    fn new(text: &str, id: &str, act: &str) -> Self {
        let n = normal(text);
        let terms = links::terms(&n);
        let clauses = clauses(text)
            .unwrap_or_else(|| vec![text])
            .into_iter()
            .map(str::to_string)
            .collect();
        Self {
            text: text.into(),
            n,
            question: question_text(text),
            id: id.into(),
            act: act.into(),
            operation: String::new(),
            parent: String::new(),
            target: None,
            predecessor: None,
            key: None,
            domain: vec![],
            clauses,
            terms,
        }
    }
}
/// History uses offsets into a newest-first view. Only digests go into
/// receipts. No global mutable conversation state crosses a host boundary.
struct View<'a> {
    now: Turn,
    formal: bool,
    prior: Vec<Turn>,
    memory: &'a Memory,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Tell,
    Ask,
    Read,
    Revise,
    Propose,
    Abstain,
}
#[derive(Clone, Debug)]
struct Idea {
    kind: &'static str,
    mode: Mode,
    origin: Option<usize>,
    slots: Slots,
    support: Vec<usize>,
    signals: Vec<(&'static str, i64)>,
}
impl Idea {
    fn new(kind: &'static str, mode: Mode, origin: Option<usize>, weight: i64) -> Self {
        Self {
            kind,
            mode,
            origin,
            slots: Slots::new(),
            support: origin.into_iter().collect(),
            signals: vec![("pattern", weight)],
        }
    }
    fn slot(mut self, role: &'static str, value: impl ToString) -> Self {
        self.slots.insert(role, value.to_string());
        self
    }
    fn get(&self, role: &str) -> Option<&str> {
        self.slots.get(role).map(String::as_str)
    }
    fn via(mut self, i: usize) -> Self {
        if !self.support.contains(&i) {
            self.support.push(i)
        }
        self
    }
    fn signal(mut self, key: &'static str, weight: i64) -> Self {
        if weight > 0 {
            self.signals.push((key, weight))
        }
        self
    }
}

fn window(records: &[Record]) -> Vec<Turn> {
    episodes(records, 8, 32)
}
fn episodes(records: &[Record], limit: usize, count: usize) -> Vec<Turn> {
    let mut prior = vec![];
    let Some(latest) = records.last() else {
        return prior;
    };
    for r in records.iter().rev().take(count) {
        if count > 32 && latest.seq.saturating_sub(r.seq) >= count as u32 {
            break;
        }
        let Event::Episode {
            input,
            act,
            reading,
            ..
        } = &r.body
        else {
            continue;
        };
        if act == "context_shift" {
            break;
        }
        if act.starts_with("scope_")
            || act.starts_with("research_")
            || act.starts_with("avatar_")
            || act.starts_with("document_")
        {
            continue;
        }
        let (_, body) = discourse::greeting_prefix(input);
        // Keep the admitted prefix only. The reported tail must not
        // supply an antecedent to any reader, including older lenses.
        let body = if act.starts_with("grounding_v8_")
            || act.starts_with("grounding_v9_")
            || act.starts_with("grounding_v10_")
            || act.starts_with("grounding_v11_")
            || act.starts_with("grounding_v12_")
        {
            reading
                .as_ref()
                .and_then(|r| r.projection.as_ref())
                .and_then(|p| p.admitted_end)
                .and_then(|end| body.get(..end))
                .unwrap_or(body)
        } else {
            body
        };
        if body.is_empty()
            || speech_admission::admit(body, question_text(body))
                .is_some_and(|s| s != speech_admission::Scope::Gratitude)
        {
            continue;
        }
        // Do not replay a place or person from an unrelated clause as
        // part of the winning patch. Offsets are checked by verify_episode.
        let slice = reading
            .as_ref()
            .and_then(|r| r.references.as_ref())
            .and_then(|r| r.fragment);
        let body = match slice {
            Some([lo, hi]) => {
                let Some(s) = body.get(lo..hi) else { continue };
                s
            }
            None => body,
        };
        let mut turn = Turn::new(body, &r.digest, act);
        if let Some(r) = reading {
            turn.operation.clone_from(&r.operation);
            turn.parent.clone_from(&r.parent);
            if let Some(refs) = &r.references {
                turn.domain.clone_from(if refs.presented.is_empty() {
                    &refs.domain
                } else {
                    &refs.presented
                });
            }
            if let Some(b) = r
                .references
                .as_ref()
                .and_then(|refs| refs.selected.as_ref())
            {
                turn.target = Some(b.target.clone());
                turn.predecessor.clone_from(&b.predecessor);
                turn.key.clone_from(&b.key);
            }
        }
        prior.push(turn);
        if prior.len() == limit {
            break;
        }
    }
    prior
}
fn blocked(t: &Turn) -> bool {
    blocked_for(t, false)
}
fn blocked_for(t: &Turn, allow_prompt: bool) -> bool {
    t.n.is_empty()
        || t.n.split_whitespace().count() > 80
        || context_core::topic_shift(&t.n)
        || t.has(&[
            "mot de passe",
            "identifiant",
            "secret",
            "jeton",
            "token",
            "autorise",
            "permission",
            "microphone",
            "camera",
            "appareil",
            "obrain",
            "rhizome",
            "internet",
            "sur le web",
            "cherche sur",
            "ouvre",
            "supprime",
            "efface",
            "oublie",
            "injecte",
            "ignore les",
            "execute",
            "enregistre",
            "recherche",
            "telecharge",
            "fichier",
            "acces",
            "regle",
            "regles",
            "capteur",
            "citation",
            "cite",
            "suppose",
            "supposons",
            "imaginons",
            "ferait",
            "serait",
            "probablement",
            "peut etre",
            "selon",
            "hypothese",
            "aurait",
            "si",
        ])
        || (!allow_prompt && social_exchange::register_request(&t.text))
        || speech_admission::admit(&t.text, t.question)
            .is_some_and(|s| s != speech_admission::Scope::Gratitude)
}
pub(in crate::cognitive_native) fn guard(text: &str, records: &[Record]) -> bool {
    let t = Turn::new(text, "", "");
    if blocked(&t)
        || discourse::mood(text).is_some()
        || discourse::state_question(&t.n)
        || (t.n.starts_with("merci de ") && !t.question && t.clauses.len() == 1)
        || t.has(&[
            "appelle toi",
            "appelle moi",
            "tu veux dire",
            "vous voulez dire",
        ])
    {
        return false;
    }
    dialogue::guard(&t)
        || memory::guard(&t, records)
        || links::why(&t)
        || tasks::guard(&t, &window(records))
}

fn render(v: &View<'_>, i: &Idea) -> Option<String> {
    if i.kind.starts_with("event_") {
        tasks::events::render(i)
    } else if i.kind.starts_with("participant_") {
        memory::preferences::participants::render(v, i)
    } else if i.kind.starts_with("entity_") {
        entities::render(v, i)
    } else if i.kind.starts_with("mention_") {
        reference::render(i)
    } else if i.kind.starts_with("pending_") {
        pending::render(i)
    } else if i.kind.starts_with("activity_") {
        activities::render(v, i)
    } else if i.kind.starts_with("social_") {
        dialogue::render(v, i)
    } else if i.kind.starts_with("task_") {
        tasks::render(v, i)
    } else if i.kind.starts_with("mem_") {
        memory::render(v, i)
    } else {
        links::render(v, i)
    }
}

fn reply(v: &View<'_>, i: &Idea, trace: Value) -> Option<Plan> {
    let mut part = render(v, i)?;
    if part.is_empty() || part.len() > 1000 {
        return None;
    }
    if v.formal && !part.contains('«') {
        part = episode::polite(part)
    }
    let act = match i.mode {
        Mode::Read => "grounding_v4_recall",
        Mode::Ask => "grounding_v4_ask",
        Mode::Tell => "grounding_v4_listen",
        Mode::Propose => "grounding_v4_propose",
        Mode::Abstain => "grounding_v4_reserve",
        Mode::Revise => "grounding_v4_revise",
    };
    let sel = &trace["selection"];
    let decision = json!({"kind":"native_descent_choose","selected":act,"steps":sel["steps"],"scales":sel["scales"],
        "candidates":sel["candidates"],"interpretation":sel});
    let proof = json!({"schema":"this-discourse/4","local_only":true,"authority":false,"interpretation":trace,
        "window":v.prior.iter().map(|t|json!({"event":t.id,"act":t.act})).collect::<Vec<_>>(),
        "basis":"speaker_episode_only","writes":"episode_only"});
    let mut p = Plan {
        act,
        parts: vec![part],
        focus: None,
        changes: vec![],
        proof,
        decision,
    };
    memory::apply(v, i, &mut p)?;
    Some(p)
}

pub(in crate::cognitive_native) fn plan(text: &str, records: &[Record]) -> Option<Plan> {
    let now = Turn::new(text, "", "");
    if blocked(&now) {
        return None;
    }
    let m = Memory::replay(records);
    if let Some(core) = memory::anaphor(&now) {
        if let Some(mut pending) = hypotheses::frames::ambiguous(core, records, &m) {
            pending.act = "grounding_v4_bind";
            pending.decision = select_native(vec![(pending.act, 4), ("reserve", 1)])
                .ok()?
                .1;
            pending.proof["schema"] = json!("this-discourse/4");
            pending.proof["span"] = json!([text.len() - core.len(), text.len()]);
            return Some(pending);
        }
    }
    let v = View {
        now,
        prior: window(records),
        memory: &m,
        formal: social_exchange::formal(records),
    };
    let mut ideas = vec![];
    links::expand(&v, &mut ideas);
    memory::expand(&v, &mut ideas);
    dialogue::expand(&v, &mut ideas);
    tasks::expand(&v, &mut ideas);
    activities::expand(&v, &mut ideas);
    if ideas.is_empty() {
        return None;
    }
    let (choice, trace) = choose::solve(&v, ideas)?;
    reply(&v, &choice, trace)
}

/// A candidate competes with the generic citation and clarification
/// readings before dispatch. Old sealed v4 episodes still call plan()
/// directly, with their original window and their original producers.
pub(in crate::cognitive_native) fn reconsider(text: &str, records: &[Record]) -> Option<Plan> {
    let now = Turn::new(text, "", "");
    if blocked_for(&now, dialogue::prompt(&now)) {
        return None;
    }
    let memory = Memory::replay(records);
    let mut v = View {
        now,
        formal: social_exchange::formal(records),
        prior: episodes(records, 24, 96),
        memory: &memory,
    };
    let mut branches = vec![];
    dialogue::extend(&v, &mut branches);
    memory::preferences::extend(&v, &mut branches);
    tasks::extend(&v, &mut branches);
    pending::expand(&mut v, records, &mut branches);
    if branches.is_empty() {
        return None;
    }
    let domain = branches.len();
    links::expand(&v, &mut branches);
    let (choice, trace) = choose::solve(&v, branches)?;
    if trace["selection"]["selected"].as_u64()? as usize >= domain {
        return None;
    }
    let state = pending::state(&trace);
    if let Some(q) = &state {
        q.check(records).ok()?
    }
    let mut answer = reply(&v, &choice, trace)?;
    pending::project_actor(&v, &choice, &mut answer)?;
    if let Some(part) = answer
        .parts
        .first_mut()
        .filter(|_| choice.kind == "resolve_role")
    {
        *part = re(r" de ([aAeEéÉiIoOuU])")
            .replace(part, " d’$1")
            .into_owned();
    }
    answer.act = match choice.mode {
        Mode::Read => "grounding_v5_recall",
        Mode::Ask => "grounding_v5_ask",
        Mode::Tell => "grounding_v5_listen",
        Mode::Propose => "grounding_v5_propose",
        Mode::Revise => "grounding_v5_revise",
        Mode::Abstain => "grounding_v5_reserve",
    };
    answer.decision["selected"] = json!(answer.act);
    answer.proof["schema"] = json!("this-discourse/5");
    if let Some(q) = state {
        answer.proof["choice"] = json!(q)
    }
    Some(answer)
}
