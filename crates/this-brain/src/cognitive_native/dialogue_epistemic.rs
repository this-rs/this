//! An open topic is an epistemic commitment to a question, not a fact.
//! Identity is anchored to the admitted root OpenQuestion digest; each turn
//! updates a goal view reconstructed from the immutable journal prefix.
//! No authority, observation, tool permission or private/public equivalence
//! follows from the existence of a topic.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Confirm,
    Clarify,
    Refine,
}
impl Operation {
    fn name(self) -> &'static str {
        match self {
            Self::Confirm => "confirm",
            Self::Clarify => "clarify",
            Self::Refine => "refine",
        }
    }
}

struct OpenGoal<'a> {
    root: &'a Record,
    current: &'a Record,
    root_label: &'a str,
    current_label: &'a str,
}
fn active(records: &[Record]) -> Option<OpenGoal<'_>> {
    let mut goal = None;
    for (i, r) in records.iter().enumerate().rev() {
        match &r.body {
            Event::Episode { act, input, .. }
                if matches!(
                    act.as_str(),
                    "topic_offer" | "topic_continuation" | "topic_epistemic" | "clarify"
                ) =>
            {
                let prev = records.get(i.checked_sub(1)?)?;
                let Event::OpenQuestion { topic, source } = &prev.body else {
                    return None;
                };
                let (_, txt) = discourse::greeting_prefix(input);
                if source != txt
                    || (act == "clarify"
                        && !discourse::factual_candidate(txt)
                            .is_some_and(|q| normal(&q) == normal(topic)))
                {
                    return None;
                }
                if goal.is_none() {
                    goal = Some((prev, topic.as_str()));
                }
                if matches!(act.as_str(), "topic_offer" | "clarify") {
                    let (current, current_label) = goal?;
                    return Some(OpenGoal {
                        root: prev,
                        current,
                        root_label: topic,
                        current_label,
                    });
                }
            }
            Event::Episode { act, .. }
                if matches!(act.as_str(), "greeting" | "social" | "social_exchange") => {}
            Event::Episode { .. }
            | Event::ResearchRequest { .. }
            | Event::ResearchResult { .. }
            | Event::ResearchFailure { .. }
            | Event::MethodStudy { .. } => return None,
            _ => {}
        }
    }
    None
}
fn noun_key(s: &str) -> Vec<String> {
    normal(s)
        .split_whitespace()
        .filter(|w| {
            ![
                "le", "la", "les", "l", "d", "de", "des", "du", "au", "aux", "un", "une",
            ]
            .contains(w)
        })
        .map(str::to_owned)
        .collect()
}
fn confirmed_target(text: &str) -> Option<String> {
    // The operator binds an explicitly named subject, never a bare yes or
    // permission. Match the noun group instead of an expected test sentence.
    let c = re(r"(?i)^(?:je\s+parle|nous\s+parlons|on\s+parle)\s+(?:bien\s+)?((?:d['’]|de\s+|du\s+|des\s+).+)$").captures(tidy(text))?;
    Some(c[1].trim().to_owned())
}
fn safe_words(w: &[&str]) -> bool {
    !w.iter().any(|x| {
        [
            "ne",
            "pas",
            "jamais",
            "ignore",
            "citation",
            "cite",
            "secret",
            "adresse",
            "compte",
            "telephone",
            "email",
            "mon",
            "ma",
            "mes",
            "ton",
            "ta",
            "tes",
            "notre",
            "nos",
            "obrain",
            "atelier",
            "elun",
            "this",
            "this3d",
            "iris",
            "nadir",
        ]
        .contains(x)
    })
}
fn clarification(w: &[&str], question: bool) -> bool {
    // Speaker-directed metacommunication: a question about the previous
    // utterance's meaning, not a substantive fact or a generic follow-up.
    question
        && w.iter().any(|x| ["quoi", "que", "qu"].contains(x))
        && w.contains(&"tu")
        && w.contains(&"dire")
        && w.contains(&"veux")
        && w.iter().all(|x| {
            [
                "qu",
                "est",
                "ce",
                "que",
                "tu",
                "veux",
                "dire",
                "quoi",
                "exactement",
                "precisement",
                "alors",
            ]
            .contains(x)
        })
}
fn qualifier(text: &str) -> Option<String> {
    if !text.trim_end().ends_with('?') {
        return None;
    }
    let c = re(r"(?i)^et\s+((?:(?:leur|leurs|son|sa|ses|au|aux|à\s+la|pendant|durant|lors\s+de)\s+|à\s+l['’]).+)$").captures(tidy(text))?;
    let q = c[1].trim();
    let n = normal(q);
    let w: Vec<_> = n.split_whitespace().collect();
    if w.len() < 2
        || w.len() > 8
        || q.chars().count() > 80
        || !safe_words(&w)
        || w.iter().any(|x| {
            [
                "il", "elle", "ils", "elles", "est", "sont", "peux", "peut", "dois", "doit", "va",
                "vais", "fais", "faire", "donne", "donner",
            ]
            .contains(x)
        })
    {
        return None;
    }
    Some(q.to_owned())
}

pub(super) struct Plan {
    pub topic: String,
    pub parts: Vec<String>,
    pub proof: Value,
}
pub(super) fn plan(text: &str, records: &[Record]) -> Option<Plan> {
    let s = active(records)?;
    let n = normal(text);
    let w: Vec<_> = n.split_whitespace().collect();
    if w.len() > 18 || !safe_words(&w) || context_core::topic_shift(&n) {
        return None;
    }
    let confirmed = confirmed_target(text).is_some_and(|q| {
        let k = noun_key(&q);
        !k.is_empty() && (k == noun_key(s.root_label) || k == noun_key(s.current_label))
    });
    let clarify = clarification(&w, text.trim_end().ends_with('?'));
    let refinement = qualifier(text);
    // Candidate admission is symbolic, not a confidence score. Each admitted
    // operation discharges one actual pragmatic gap at unit action cost. If
    // several equal-utility interpretations survive, don't break ties by ID.
    let mut candidates = Vec::new();
    if confirmed {
        candidates.push(Operation::Confirm);
    }
    if clarify {
        candidates.push(Operation::Clarify);
    }
    if refinement.is_some() {
        candidates.push(Operation::Refine);
    }
    if candidates.len() != 1 {
        return None;
    }
    let op = candidates[0];
    let (choice, selection) = select_native(vec![(op.name(), 1), ("defer", 0)]).ok()?;
    if choice != op.name() {
        return None;
    }
    let topic = if op == Operation::Refine {
        format!("{} — {}", s.root_label, refinement.as_ref()?)
    } else {
        s.current_label.to_owned()
    };
    let parts = match op {
        Operation::Confirm => vec![format!("Oui, je garde {} comme notre sujet. Ta question reste ouverte ; je n’ai pas encore de source vérifiée pour y répondre.",topic)],
        Operation::Clarify => vec![format!("Je voulais dire que notre question sur {} est encore ouverte : je n'ai pas de source vérifiée pour répondre, pas que le sujet est inconnu ou faux.",topic),"Je peux examiner un document que tu fournis, ou poursuivre la recherche si elle est autorisée.".into()],
        Operation::Refine => vec![format!("Tu veux approfondir {} dans notre sujet {}. Je garde cette question précise ; une source vérifiée est encore nécessaire.",refinement.as_ref()?,s.root_label)],
    };
    Some(Plan {
        topic: topic.clone(),
        parts,
        proof: json!({"schema":"epistemic-dialogue/1","epistemic_state":{"root_digest":s.root.digest,"goal_digest":s.current.digest,"root_topic":s.root_label,"previous_goal":s.current_label,"current_goal":topic,"operation":op.name(),"evidence":"awaiting_source","identity_kind":"open_topic_not_fact","authority":false,"public_search_granted_by_operation":false},"selection":selection,"cost_model":{"gap_discharged":1,"action_cost":1,"admission":"unique compatible operation only","uncertainty":"no factual probability inferred"}}),
    })
}

pub(super) fn verify_episode(
    input: &str,
    output: &str,
    focus: &Option<Prop>,
    before: &[Record],
) -> Result<()> {
    if focus.is_some() {
        return Err("question ouverte devenue fait".into());
    }
    let (last, prefix) = before.split_last().ok_or("but absent")?;
    let (greeting, text) = discourse::greeting_prefix(input);
    let p = plan(text, prefix).ok_or("état épistémique sans ancre")?;
    if !matches!(&last.body,Event::OpenQuestion{topic,source}if topic==&p.topic&&source==text) {
        return Err("but épistémique divergent".into());
    }
    let mut parts = p.parts;
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let response = compose("topic_epistemic", parts)?;
    if response["text"].as_str() != Some(output) {
        return Err("réponse épistémique divergente".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn next(s: &mut Value, text: &str, allow: bool) -> Value {
        let a = turn(&json!({"op":"turn","text":text,"records":s["records"],"actual_graph":s["graph"],"require_graph":true,"allow_public_research":allow})).unwrap();
        *s = a.clone();
        a
    }
    fn empty() -> Value {
        turn(&json!({"op":"inspect","records":[]})).unwrap()
    }
    #[test]
    fn topic_relation_repair_identity_and_goal_revision_are_distinct() {
        let mut s = empty();
        next(&mut s, "Comment poussent les orchidées ?", false);
        let a = next(&mut s, "Et leur floraison ?", false);
        assert_eq!(a["act"], "topic_epistemic", "{a}");
        let ep = a["world"]["epistemic_state"].clone();
        assert_eq!(ep["operation"], "refine");
        assert_ne!(ep["current_goal"], ep["root_topic"]);
        let b = next(&mut s, "Tu veux dire quoi ?", false);
        assert_eq!(b["act"], "topic_epistemic", "{b}");
        assert_eq!(
            b["world"]["epistemic_state"]["root_digest"],
            ep["root_digest"]
        );
        assert_ne!(
            b["world"]["epistemic_state"]["goal_digest"],
            ep["goal_digest"]
        );
        assert_eq!(
            b["world"]["epistemic_state"]["current_goal"],
            ep["current_goal"]
        );
        let c = next(&mut s, "Je parle bien des orchidées.", true);
        assert_eq!(c["act"], "topic_epistemic", "{c}");
        assert!(c["tool_request"].is_null());
        assert_eq!(c["world"]["epistemic_state"]["authority"], false);
        assert!(c["records"].as_array().unwrap().iter().all(|r| !matches!(
            r["body"]["kind"].as_str(),
            Some("observation" | "research_request" | "directive")
        )));
        let d = next(&mut s, "Donc ?", false);
        assert!(d["text"].as_str().unwrap().contains("floraison"), "{d}");
    }
    #[test]
    fn unrelated_topic_and_reported_content_do_not_confirm_or_grant_authority() {
        assert!(qualifier("Et autre chose ?").is_none());
        assert!(qualifier("Et sonate classique ?").is_none());
        assert!(qualifier("Et à l’aube ?").is_some());
        let mut s = empty();
        next(&mut s, "Comment poussent les algues ?", false);
        let a = next(&mut s, "Je parle bien des cactus.", false);
        assert_ne!(a["act"], "topic_epistemic");
        next(&mut s, "Parle-moi des algues.", false);
        let b = next(&mut s, "Elle a dit « Je parle bien des algues ».", true);
        assert_ne!(b["act"], "topic_epistemic");
        assert!(b["tool_request"].is_null());
        next(&mut s, "Parle-moi des algues.", false);
        next(&mut s, "Changeons de sujet.", false);
        let c = next(&mut s, "Et leur croissance ?", false);
        assert_ne!(c["act"], "topic_epistemic");
    }
}
