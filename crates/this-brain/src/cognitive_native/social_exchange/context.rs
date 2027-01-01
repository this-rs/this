//! Reopen a short uninterrupted stretch of dialogue. Only explicitly requested
//! address/length choices can survive a topic boundary. Never derive them from
//! a name, quoted text, or the system's own wording.
use super::*;

pub(super) struct Turn<'a> {
    pub record: &'a Record,
    pub source: &'a str,
    pub output: &'a str,
    pub nodes: Vec<Node>,
}

impl Turn<'_> {
    pub fn report(&self) -> Option<&Node> {
        self.nodes.iter().rev().find(|n| n.kind.user())
    }

    pub fn asks_state(&self) -> bool {
        let n = normal(self.output);
        self.output.contains('?')
            && [
                "comment vas tu",
                "comment tu vas",
                "comment ca va",
                "comment te sens tu",
                "comment allez vous",
                "comment vous sentez vous",
                "comment se passe ta journee",
                "comment se passe votre journee",
                "et toi ca va",
                "et vous ca va",
            ]
            .iter()
            .any(|q| n.contains(q))
    }
}

pub(super) struct Context<'a> {
    pub turns: Vec<Turn<'a>>,
    pub style: Style<'a>,
}

impl<'a> Context<'a> {
    pub fn read(records: &'a [Record]) -> Self {
        let mut turns = vec![];
        let mut expected = records.last().map(|r| r.seq);
        for r in records.iter().rev().take(6) {
            if Some(r.seq) != expected {
                break;
            }
            expected = r.seq.checked_sub(1);
            let Event::Episode {
                input, output, act, ..
            } = &r.body
            else {
                break;
            };
            if !matches!(
                act.as_str(),
                "greeting"
                    | "social"
                    | "mood"
                    | "social_exchange"
                    | "social_continue"
                    | "social_recall"
                    | "social_repair"
            ) {
                break;
            }
            let source = discourse::greeting_prefix(input).1;
            let nodes = if matches!(
                act.as_str(),
                "social_exchange" | "social_continue" | "mood" | "social"
            ) {
                analyse(source, true).map(|p| p.nodes).unwrap_or_default()
            } else {
                vec![]
            };
            if nodes
                .iter()
                .any(|n| matches!(n.kind, Kind::Farewell | Kind::Decline))
            {
                break;
            }
            turns.push(Turn {
                record: r,
                source,
                output,
                nodes,
            });
        }
        Self {
            turns,
            style: Style::read(records),
        }
    }

    pub fn report(&self) -> Option<&Turn<'a>> {
        self.turns.iter().find(|t| t.report().is_some())
    }

    pub fn anchor(&self) -> Option<&'a Record> {
        let last = self.turns.first()?;
        if last.asks_state() || last.report().is_some() {
            return Some(last.record);
        }
        // A reciprocal question can resume the same report across gratitude
        // or a short acknowledgement, but a new topic already broke the run.
        self.report().map(|t| t.record)
    }
}

#[derive(Default)]
pub(super) struct Style<'a> {
    pub address: Option<bool>,
    pub brief: bool,
    pub no_questions: bool,
    pub evidence: Vec<&'a str>,
}

impl<'a> Style<'a> {
    pub fn read(records: &'a [Record]) -> Self {
        let mut style = Self::default();
        let mut length = None;
        let mut questions = None;
        for r in records.iter().rev() {
            let before = (style.address, length, questions);
            for k in preferences(r) {
                match k {
                    Kind::Formal | Kind::Informal if style.address.is_none() => {
                        style.address = Some(k == Kind::Formal)
                    }
                    Kind::Brief | Kind::Scene(Scene::Expand) if length.is_none() => {
                        length = Some(k == Kind::Brief)
                    }
                    Kind::NoQuestions | Kind::Scene(Scene::InviteQuestion)
                        if questions.is_none() =>
                    {
                        questions = Some(k == Kind::NoQuestions)
                    }
                    _ => {}
                }
            }
            if before != (style.address, length, questions) {
                style.evidence.push(r.digest.as_str());
            }
            if style.address.is_some() && length.is_some() && questions.is_some() {
                break;
            }
        }
        style.brief = length.unwrap_or(false);
        style.no_questions = questions.unwrap_or(false);
        style
    }
}

pub(super) fn preferences(r: &Record) -> Vec<Kind> {
    let source = match &r.body {
        Event::Episode { input, act, .. }
            if matches!(act.as_str(), "social_exchange" | "social_continue") =>
        {
            discourse::greeting_prefix(input).1
        }
        Event::Directive { directive } if directive.kind == "style" => directive.source.as_str(),
        _ => return vec![],
    };
    if !might_style(source) {
        return vec![];
    }
    // Old style directives were admitted under a different, narrower
    // vocabulary. Never infer additional preferences from their free text.
    let analysis = if matches!(r.body, Event::Directive { .. }) {
        analyse(source, true)
    } else {
        lattice(source, true, true)
    };
    analysis
        .map(|a| {
            a.nodes
                .iter()
                .filter_map(|n| preference_kind(n.kind))
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn might_style(text: &str) -> bool {
    let n = normal(text);
    [
        "tuto",
        "vouvo",
        "repon",
        "question",
        "court",
        "bref",
        "breve",
        "concis",
        "developper",
        "moi tu",
        "moi vous",
        "dit tu",
        "dit vous",
        "dire tu",
        "dire vous",
        "simple",
    ]
    .iter()
    .any(|a| n.contains(a))
}

pub(super) fn preference_kind(k: Kind) -> Option<Kind> {
    match k {
        Kind::Scene(Scene::Shorten) => Some(Kind::Brief),
        Kind::Scene(Scene::Silence) => Some(Kind::NoQuestions),
        Kind::Scene(Scene::Formal) => Some(Kind::Formal),
        Kind::Scene(Scene::Informal) => Some(Kind::Informal),
        Kind::Formal
        | Kind::Informal
        | Kind::Brief
        | Kind::NoQuestions
        | Kind::Scene(Scene::Expand | Scene::InviteQuestion) => Some(k),
        _ => None,
    }
}

// A bare reciprocal can inherit a predicate from the immediately preceding
// personal declaration. A third party, a question or a stale focus cannot.
pub(super) fn reciprocal(records: &[Record]) -> Option<(&Record, &Record, Kind)> {
    let (episode, before) = records.split_last()?;
    let Event::Episode {
        act,
        focus: Some(p),
        ..
    } = &episode.body
    else {
        return None;
    };
    if !matches!(
        act.as_str(),
        "grounding_inform" | "grounding_v3_inform" | "observe"
    ) || p.subject != "toi"
    {
        return None;
    }
    let kind = match p.predicate.as_str() {
        "nom" | "surnom" => Kind::PersonaName,
        "habite" => Kind::Residence,
        "aime" | "adore" | "préfère" | "déteste" | "écoute" | "pratique" | "joue" => {
            Kind::Taste
        }
        _ => return None,
    };
    let observation = before.last()?;
    if observation.seq.checked_add(1) != Some(episode.seq)
        || !matches!(&observation.body,Event::Observation{prop,..} if prop==p)
    {
        return None;
    }
    Some((episode, observation, kind))
}
