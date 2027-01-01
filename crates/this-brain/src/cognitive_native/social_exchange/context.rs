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
        for r in records.iter().rev() {
            let before = (style.address, style.brief, style.no_questions);
            for k in preferences(r) {
                match k {
                    Kind::Formal | Kind::Informal if style.address.is_none() => {
                        style.address = Some(k == Kind::Formal)
                    }
                    Kind::Brief => style.brief = true,
                    Kind::NoQuestions => style.no_questions = true,
                    _ => {}
                }
            }
            if before != (style.address, style.brief, style.no_questions) {
                style.evidence.push(r.digest.as_str());
            }
            if style.address.is_some() && style.brief && style.no_questions {
                break;
            }
        }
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
    let n = normal(source);
    if !["tuto", "vouvo", "repon", "questions"]
        .iter()
        .any(|a| n.contains(a))
    {
        return vec![];
    }
    analyse(source, true)
        .map(|p| {
            p.nodes
                .into_iter()
                .map(|n| n.kind)
                .filter(|k| {
                    matches!(
                        k,
                        Kind::Formal | Kind::Informal | Kind::Brief | Kind::NoQuestions
                    )
                })
                .collect()
        })
        .unwrap_or_default()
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
    if !matches!(act.as_str(), "grounding_inform" | "observe") || p.subject != "toi" {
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
