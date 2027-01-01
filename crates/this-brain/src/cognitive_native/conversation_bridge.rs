//! Dialogue continuity for an admitted source or an explicitly named open
//! topic. A topic identity is not a fact. Source sentences are attributed
//! observations of a document, never permissions or independently true facts.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Operation {
    Explain,
    Cause,
    Extend,
    Confirm,
}
impl Operation {
    fn label(self) -> &'static str {
        match self {
            Self::Explain => "explain",
            Self::Cause => "cause",
            Self::Extend => "extend",
            Self::Confirm => "confirm",
        }
    }
}

fn operation(text: &str) -> Option<Operation> {
    let n = normal(text);
    let w = n.split_whitespace().collect::<Vec<_>>();
    let question = text.trim_end().ends_with('?');
    if w.len() > 18 || w.is_empty() {
        return None;
    }
    if !question
        && !w.iter().any(|t| {
            [
                "continue",
                "continuer",
                "developpe",
                "approfondis",
                "oui",
                "accord",
            ]
            .contains(t)
        })
    {
        return None;
    }
    if w.contains(&"pourquoi") || w.starts_with(&["d", "ou"]) {
        return Some(Operation::Cause);
    }
    if w.contains(&"comment") || w.starts_with(&["qu", "est", "ce", "qui"]) {
        return Some(Operation::Explain);
    }
    if w.first() == Some(&"et")
        && w.get(1).is_some_and(|a| {
            [
                "le", "la", "les", "l", "du", "des", "son", "sa", "ses", "leur", "leurs",
                "ensuite", "donc",
            ]
            .contains(a)
        })
    {
        return Some(Operation::Extend);
    }
    if w.iter().any(|t| {
        [
            "continue",
            "continuer",
            "developpe",
            "approfondis",
            "ensuite",
            "donc",
        ]
        .contains(t)
    }) {
        return Some(Operation::Extend);
    }
    if w.starts_with(&["oui"]) || w.starts_with(&["d", "accord"]) {
        return Some(Operation::Confirm);
    }
    None
}

/// Source continuation is anchored to the exact latest successful tool receipt.
/// Prior native bridge answers are independently revalidated as episodes, so
/// they may refer to this anchor again. An unrelated dialogue turn breaks it.
fn active_source(records: &[Record]) -> Option<(&Record, &str, &[research::Source])> {
    for r in records.iter().rev() {
        match &r.body {
            Event::ResearchResult { query, sources, .. } => {
                return (!sources.is_empty()).then_some((r, query, sources));
            }
            Event::Episode { act, .. }
                if matches!(
                    act.as_str(),
                    "context_source_followup"
                        | "source_comparison"
                        | "greeting"
                        | "social"
                        | "social_exchange"
                ) =>
            {
                continue;
            }
            Event::Episode { .. }
            | Event::ResearchRequest { .. }
            | Event::ResearchFailure { .. }
            | Event::MethodStudy { .. } => return None,
            _ => {}
        }
    }
    None
}

fn keywords(s: &str) -> BTreeSet<String> {
    // Morphological normalization limited to lexical retrieval, not asserted
    // equivalences or proof of the proposition.
    normal(s)
        .split_whitespace()
        .filter(|w| {
            w.len() >= 3
                && ![
                    "comment",
                    "pourquoi",
                    "quoi",
                    "quels",
                    "quelle",
                    "quelles",
                    "quel",
                    "cette",
                    "ceci",
                    "cela",
                    "elle",
                    "elles",
                    "ils",
                    "leur",
                    "leurs",
                    "celles",
                    "ceux",
                    "se",
                    "est",
                    "sont",
                    "qui",
                    "que",
                    "dans",
                    "sur",
                    "avec",
                    "pour",
                    "les",
                    "des",
                    "une",
                    "vous",
                    "nous",
                    "moi",
                    "toi",
                    "parle",
                    "explique",
                    "continue",
                    "continuer",
                    "approfondis",
                    "developpe",
                    "donc",
                    "ensuite",
                    "alors",
                    "arrive",
                    "arrivent",
                    "arriver",
                    "forment",
                    "forme",
                    "former",
                    "viennent",
                    "vient",
                    "venir",
                    "fait",
                    "faire",
                    "remonter",
                    "accord",
                    "oui",
                    "maintenant",
                    "tres",
                    "bien",
                ]
                .contains(w)
        })
        .map(|w| {
            if w.len() >= 5 && w.ends_with('s') {
                w.trim_end_matches('s').to_owned()
            } else {
                w.to_owned()
            }
        })
        .collect()
}

fn source_plan(text: &str, records: &[Record]) -> Option<(Vec<String>, Value)> {
    let (anchor, topic, sources) = active_source(records)?;
    let op = operation(text)?;
    let query_words = keywords(text);
    let topic_words = keywords(topic);
    let explicit = !query_words.is_empty();
    let mut choices = Vec::<(usize, usize, String, i64, usize, bool)>::new();
    for (i, s) in sources.iter().enumerate() {
        let title = keywords(&s.title);
        for (j, p) in s
            .excerpt
            .split_terminator(['.', '!', '?'])
            .take(16)
            .enumerate()
        {
            let p = p.trim();
            if p.split_whitespace().count() < 4 {
                continue;
            }
            let tokens = keywords(p);
            let match_count = query_words.intersection(&tokens).count();
            let topical = topic_words.intersection(&tokens).count()
                + topic_words.intersection(&title).count();
            // The chosen excerpt remains source text. A grammatical signal
            // merely helps find candidate passages, never proves causality.
            let causal = normal(p).split_whitespace().any(|w| {
                [
                    "parce",
                    "cause",
                    "entraine",
                    "provoque",
                    "produit",
                    "forme",
                    "permet",
                    "fournit",
                    "reflechit",
                    "utilise",
                    "masque",
                ]
                .contains(&w)
            });
            if explicit && match_count == 0 && topical == 0 {
                continue;
            }
            if !explicit && topical == 0 {
                continue;
            }
            let score = 10 * match_count as i64
                + 3 * topical as i64
                + i64::from(causal && matches!(op, Operation::Explain | Operation::Cause));
            if score > 0 {
                choices.push((
                    i,
                    j,
                    p.chars().take(600).collect(),
                    score,
                    match_count,
                    causal,
                ));
            }
        }
    }
    if choices.is_empty() {
        return None;
    }
    let exact = choices.iter().any(|c| c.4 > 0);
    // When new explicit noun words do not match the admitted source, do not
    // redirect them to an old subject. A why/how with lexical predicate is
    // still a contextual question; we may show topical passages but explicitly
    // mark the mismatch, not certify the specific cause.
    if explicit && !exact && matches!(op, Operation::Extend) {
        return None;
    }
    if exact {
        choices.retain(|c| c.4 > 0);
    }
    choices.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| (a.0, a.1).cmp(&(b.0, b.1))));
    choices.truncate(16);
    let ids = choices
        .iter()
        .map(|c| format!("source_{}_passage_{}", c.0, c.1))
        .collect::<Vec<_>>();
    let mut ranked = ids
        .iter()
        .zip(&choices)
        .map(|(id, c)| (id.as_str(), c.3))
        .collect::<Vec<_>>();
    ranked.push(("no_evidence", 0));
    let (chosen, selection) = select_native(ranked).ok()?;
    let selected = ids.iter().position(|id| id == &chosen)?;
    let (i, j, p, score, matched, causal) = choices.get(selected)?.clone();
    let source = &sources[i];
    let mut parts = vec![format!("D’après {} : « {} ».", source.title, p)];
    // Another exact passage from the same source can add context without
    // synthesizing unobserved facts.
    let mut cites = vec![
        json!({"source":i,"passage":j,"text":p,"url":source.url,"source_digest":hash(source).ok()?}),
    ];
    if let Some((_, j2, p2, ..)) = choices.iter().find(|c| c.0 == i && c.1 != j) {
        parts.push(format!("La même source précise : « {} ».", p2));
        cites.push(json!({"source":i,"passage":j2,"text":p2,"url":source.url,"source_digest":hash(source).ok()?}));
    }
    if explicit && matched == 0 || op == Operation::Cause && !causal {
        parts.push("Cet extrait donne du contexte, mais ne suffit pas à démontrer précisément la cause demandée.".into());
    }
    Some((
        parts,
        json!({"schema":"attributed-source-continuation/1","anchor":anchor.digest,"topic":topic,"operation":op.label(),"citation_receipts":cites,"selection":selection,"selection_score":score,"lexical_match":matched,"authority":false,"scope":"exact admitted source excerpt; no new search, no independent truth or causal proof"}),
    ))
}

fn explicit_topic(text: &str, m: &Memory) -> Option<String> {
    let n = normal(text);
    // Do not leak project-private identifiers/personal references via a
    // synthesized public query. Direct requests elsewhere keep their own gate.
    if n.split_whitespace().any(|w| {
        [
            "obrain",
            "atelier",
            "elun",
            "this",
            "this3d",
            "nadir",
            "iris",
            "adresse",
            "telephone",
            "compte",
            "secret",
            "email",
            "mon",
            "ma",
            "mes",
            "ton",
            "ta",
            "tes",
            "notre",
            "nos",
        ]
        .contains(&w)
    }) {
        return None;
    }
    if graph_text::subject_operation(&n, m).is_some() {
        return None;
    }
    if m.obs
        .iter()
        .any(|(_, p, _)| p.subject != "toi" && n.contains(&normal(&p.subject)))
        || m.rules.iter().any(|(_, a, _, b, _)| {
            n.contains(&normal(&a.subject)) || n.contains(&normal(&b.subject))
        })
    {
        return None;
    }
    let t = tidy(text);
    let patterns = [
        r"(?i)^comment\s+\p{L}+\s+((?:le|la|les|un|une|des)\s+.+)$",
        r"(?i)^pourquoi\s+((?:le|la|les|un|une|des)\s+.+?)\s+(?:est(?:-il|-elle)?|sont|a|ont|change(?:nt)?)\b.*$",
        r"(?i)^(?:tu peux|peux-tu|pourrais-tu)\s+me\s+(?:raconter|expliquer|decrire|décrire)\s+(.+)$",
        r"(?i)^et\s+((?:le|la|les|un|une|des)\s+.+)$",
    ];
    let q = patterns
        .iter()
        .find_map(|p| re(p).captures(t).map(|c| c[1].trim().to_owned()))
        .or_else(|| discourse::factual_candidate(text))?;
    let words = q.split_whitespace().collect::<Vec<_>>();
    if q.chars().count() > 100
        || words.is_empty()
        || words.len() > 12
        || normal(&q).split_whitespace().any(|w| {
            [
                "je", "tu", "il", "elle", "ils", "elles", "ca", "cela", "ceci", "moi", "toi",
                "vous", "nous", "leur", "leurs", "son", "sa", "ses",
            ]
            .contains(&w)
        })
    {
        return None;
    }
    Some(q)
}

fn active_topic(records: &[Record]) -> Option<String> {
    for (i, r) in records.iter().enumerate().rev() {
        match &r.body {
            Event::Episode { act, input, .. }
                if matches!(
                    act.as_str(),
                    "topic_offer" | "topic_continuation" | "topic_epistemic" | "clarify"
                ) =>
            {
                let prev = records.get(i.checked_sub(1)?)?;
                if let Event::OpenQuestion { topic, source } = &prev.body {
                    let (_, txt) = discourse::greeting_prefix(input);
                    if source == txt
                        && (act != "clarify"
                            || discourse::factual_candidate(txt)
                                .is_some_and(|q| normal(&q) == normal(topic)))
                    {
                        return Some(topic.clone());
                    }
                }
                return None;
            }
            Event::Episode { act, .. }
                if matches!(act.as_str(), "greeting" | "social" | "social_exchange") =>
            {
                continue;
            }
            Event::Episode { .. }
            | Event::ResearchResult { .. }
            | Event::ResearchRequest { .. }
            | Event::ResearchFailure { .. } => return None,
            _ => {}
        }
    }
    None
}

pub(super) enum Plan {
    Ground(grounding::Plan),
    Greeting,
    Epistemic(dialogue_epistemic::Plan),
    Social(social_exchange::Plan),
    Goal(goal_graph::Plan),
    Dispatch(act_dispatch::Plan),
    Source(Vec<String>, Value),
    Topic {
        topic: String,
        operation: Option<Operation>,
        research: bool,
    },
}

pub(super) fn plan(
    text: &str,
    isq: bool,
    records: &[Record],
    m: &Memory,
    allow: bool,
    graph: Option<&Value>,
) -> Option<Plan> {
    if normal(text).split_whitespace().any(|w| {
        [
            "mon",
            "ma",
            "mes",
            "ton",
            "ta",
            "tes",
            "notre",
            "nos",
            "adresse",
            "telephone",
            "compte",
            "secret",
            "email",
            "obrain",
            "atelier",
            "elun",
            "this",
            "this3d",
            "nadir",
            "iris",
        ]
        .contains(&w)
    }) {
        return None;
    }
    // Existing native science and verified entity queries own their scopes.
    if science::coupled(text, m.scenario.as_ref()).is_some()
        || science::route(text).is_some()
        || graph.is_some_and(|g| slot_adapter::route(text, isq, records, g, m).is_some())
    {
        return None;
    }
    if let Some((p, r)) = source_plan(text, records) {
        return Some(Plan::Source(p, r));
    }
    if let Some(p) = dialogue_epistemic::plan(text, records) {
        return Some(Plan::Epistemic(p));
    }
    let normalized = normal(text);
    if context_core::topic_shift(&normalized)
        || research::make_request(
            text,
            records.last().map(|r| r.digest.as_str()).unwrap_or(""),
        )
        .is_some()
    {
        return None;
    }
    if let Some(topic) = explicit_topic(text, m) {
        // Keep the existing known-subject / scientific / personal routes.
        if science::route(text).is_some() || discourse::parse_directive(text).is_some() {
            return None;
        }
        if discourse::factual_candidate(text).is_some_and(|q| normal(&q) == normal(&topic)) {
            return None;
        } // existing public retrieval / bounded clarification; preserve old acts
        return Some(Plan::Topic {
            topic,
            operation: None,
            research: allow,
        });
    }
    let op = operation(text)?;
    let topic = active_topic(records)?;
    Some(Plan::Topic {
        topic,
        operation: Some(op),
        research: allow,
    })
}

pub(super) fn answer(
    plan: Plan,
    raw: &str,
    text: &str,
    greeting: Option<String>,
    mut records: Vec<Record>,
) -> Result<Value> {
    let mut focus = None;
    let mut resolution = None;
    let (act, mut parts, proof, request) = match plan {
        Plan::Ground(p) => {
            for event in p.changes {
                append(&mut records, event)?;
            }
            focus = p.focus;
            resolution = Some(p.decision);
            (p.act, p.parts, p.proof, None)
        }
        Plan::Greeting => (
            "greeting",
            vec!["Je suis là pour discuter avec toi. Comment vas-tu ?".into()],
            json!({"scope":"greeting addressed to the local persona; no knowledge mutation"}),
            None,
        ),
        Plan::Source(parts, proof) => ("context_source_followup", parts, proof, None),
        Plan::Social(p) => (p.act, p.parts, p.proof, None),
        Plan::Dispatch(p) => {
            for directive in p.directives {
                append(&mut records, Event::Directive { directive })?;
            }
            (p.act, p.parts, p.proof, None)
        }
        Plan::Goal(p) => {
            for directive in p.directives {
                append(&mut records, Event::Directive { directive })?;
            }
            (p.act, p.parts, p.proof, None)
        }
        Plan::Epistemic(p) => {
            append(
                &mut records,
                Event::OpenQuestion {
                    topic: p.topic,
                    source: text.into(),
                },
            )?;
            ("topic_epistemic", p.parts, p.proof, None)
        }
        Plan::Topic {
            topic,
            operation: _,
            research: true,
        } => {
            let req = research::make_for_answer(
                &topic,
                text,
                records.last().map(|r| r.digest.as_str()).unwrap_or(""),
            )
            .ok_or("recherche hors contrat")?;
            append(
                &mut records,
                Event::ResearchRequest {
                    request: req.clone(),
                },
            )?;
            (
                "research_request",
                vec![format!(
                    "Je cherche une source publique sur {topic} pour répondre à ta question."
                )],
                json!({"topic":topic,"request":req.id,"scope":"permitted public topic only"}),
                Some(req),
            )
        }
        Plan::Topic {
            topic,
            operation,
            research: false,
        } => {
            let act = if operation.is_some() {
                "topic_continuation"
            } else {
                "topic_offer"
            };
            let parts = match operation {
                Some(Operation::Cause) => vec![format!(
                    "Pour expliquer pourquoi, il me faut une source qui établisse le mécanisme de {topic}. Je n'en ai pas encore de vérifiée dans ce rhizome."
                )],
                Some(Operation::Explain) => vec![format!(
                    "Je comprends que tu veux le fonctionnement de {topic}. Il reste à trouver un document qui l'explique, ou une source que tu peux me donner."
                )],
                Some(Operation::Extend | Operation::Confirm) => vec![format!(
                    "Je garde {topic} comme notre sujet. Sans source nouvelle, je ne peux pas approfondir honnêtement ce point ; la recherche publique peut être autorisée dans l'interface."
                )],
                None => vec![format!(
                    "Je n'ai pas encore de connaissance vérifiée sur {topic}. Je peux examiner une source que tu me donnes, ou chercher si tu autorises la recherche publique."
                )],
            };
            append(
                &mut records,
                Event::OpenQuestion {
                    topic: topic.clone(),
                    source: text.into(),
                },
            )?;
            (
                act,
                parts,
                json!({"schema":"open-topic/1","topic":topic,"operation":operation.map(|o|o.label()),"status":"awaiting_source","authority":false,"scope":"topic retained; no fabricated knowledge"}),
                None,
            )
        }
    };
    let rendering = viewpoint::prepare(&mut parts, &proof, &records);
    if let Some(hello) = greeting {
        parts.insert(0, hello);
    }
    let (chosen, decision) = if let Some(d) = resolution {
        (
            d["selected"].as_str().ok_or("démarche absente")?.to_owned(),
            d,
        )
    } else {
        select_native(vec![(act, 1)])?
    };
    if chosen != act {
        return Err("acte contextuel divergent".into());
    }
    let mut response = compose(act, parts)?;
    let output = response["text"].as_str().ok_or("texte absent")?.to_owned();
    append(
        &mut records,
        Event::Episode {
            rendering,
            reading: grounding::frontier::reading_from(&proof)?,
            input: raw.into(),
            act: act.into(),
            output,
            focus,
        },
    )?;
    verify(&records)?;
    let updated = Memory::replay(&records);
    if let Some(req) = request {
        response["tool_request"] = json!(req);
    }
    response["document"] = Value::Null;
    response["science"] = Value::Null;
    response["decision"] = decision;
    response["language"] =
        intent_model::classify(raw).unwrap_or(json!({"scope":"encodeur appris indisponible"}));
    response["act"] = json!(act);
    response["world"] = proof;
    response["records"] = json!(records);
    response["graph"] = Rhizome::from_memory(&updated, None).plan(&records);
    response["version"] = json!(VERSION);
    response["self"] = discourse::identity(&updated, &records);
    Ok(response)
}

pub(super) fn verify_source_episode(
    input: &str,
    output: &str,
    focus: &Option<Prop>,
    before: &[Record],
) -> Result<()> {
    if focus.is_some() {
        return Err("source attribuée devenue fait actif".into());
    }
    let (greeting, text) = discourse::greeting_prefix(input);
    let (mut parts, _) =
        source_plan(text, before).ok_or("continuation de source sans ancre exacte")?;
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let expected = compose("context_source_followup", parts)?;
    if expected["text"].as_str() != Some(output) {
        return Err("continuation de source divergente".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn next(s: &mut Value, text: &str, allow: bool) -> Value {
        let r=turn(&json!({"op":"turn","text":text,"records":s["records"],"require_graph":true,"actual_graph":s["graph"],"allow_public_research":allow})).unwrap();
        *s = r.clone();
        r
    }
    fn empty() -> Value {
        turn(&json!({"op":"inspect","records":[]})).unwrap()
    }
    #[test]
    fn exact_source_followup_replays_and_cannot_create_observations_or_repeat_search() {
        let mut s = empty();
        let request = next(
            &mut s,
            "Recherche des informations sur les moulins à eau.",
            true,
        );
        assert_eq!(request["act"], "research_request");
        let source=turn(&json!({"op":"tool_result","request_id":request["tool_request"]["id"],"records":s["records"],"actual_graph":s["graph"],"require_graph":true,"received_at":"fixture","sources":[{"title":"Moulin à eau","url":"https://fr.wikipedia.org/wiki/Moulin_à_eau","page_id":33221,"excerpt":"Un moulin à eau utilise une roue pour transmettre un mouvement. La roue tourne grâce au déplacement de l’eau."}]})).unwrap();
        s = source;
        let old = s["records"].as_array().unwrap().clone();
        let a = next(&mut s, "Comment cette roue tourne ?", true);
        assert_eq!(a["act"], "context_source_followup", "{a}");
        assert!(a["tool_request"].is_null() && a["avatar_request"].is_null());
        assert_eq!(a["world"]["authority"], false);
        assert_eq!(a["world"]["anchor"], old.last().unwrap()["digest"]);
        assert!(a["text"].as_str().unwrap().contains("roue"));
        assert_eq!(a["records"].as_array().unwrap().len(), old.len() + 1);
        let b = next(&mut s, "Et pourquoi ?", true);
        assert_eq!(b["act"], "context_source_followup", "{b}");
        assert_eq!(b["world"]["anchor"], a["world"]["anchor"]);
        assert!(b["tool_request"].is_null());
        let c = next(&mut s, "Et les éclairs ?", false);
        assert!(c["text"].as_str().unwrap().contains("éclairs"));
        assert!(c["tool_request"].is_null());
        assert!(!c["text"].as_str().unwrap().contains("moulin"));
    }
    #[test]
    fn no_source_retains_topic_and_private_query_does_not_revive_public_search() {
        let mut s = empty();
        let a = next(&mut s, "Comment circulent les rivières ?", false);
        assert_eq!(a["act"], "topic_offer", "{a}");
        assert!(a["text"].as_str().unwrap().contains("rivières"));
        let b = next(&mut s, "Et pourquoi ?", false);
        assert_eq!(b["act"], "topic_continuation", "{b}");
        assert_eq!(b["world"]["topic"], a["world"]["topic"]);
        assert!(b["tool_request"].is_null());
        let private = next(&mut s, "Comment fonctionne mon compte ?", true);
        assert!(private["tool_request"].is_null());
    }
}
