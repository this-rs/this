//! Bounded discourse lenses over the authenticated journal. Fragments are
//! derived from speaker turns. They are never appended as ground truth.
use super::*;
mod activities;
mod choose;
mod dialogue;
mod links;
mod memory;
mod tasks;
type Slots = BTreeMap<&'static str, String>;

#[derive(Debug)]
struct Turn {
    text: String,
    n: String,
    question: bool,
    id: String,
    act: String,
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
    let mut prior = vec![];
    for r in records.iter().rev().take(32) {
        let Event::Episode { input, act, .. } = &r.body else {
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
        if body.is_empty()
            || speech_admission::admit(body, question_text(body))
                .is_some_and(|s| s != speech_admission::Scope::Gratitude)
        {
            continue;
        }
        prior.push(Turn::new(body, &r.digest, act));
        if prior.len() == 8 {
            break;
        }
    }
    prior
}
fn blocked(t: &Turn) -> bool {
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
        || social_exchange::register_request(&t.text)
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
    if i.kind.starts_with("activity_") {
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
