//! Complete-coverage composite goal admission over exact spans. Social,
//! project and constraint obligations are distinct, with a native proof of
//! their dependencies. User constraints are specifications, not world facts,
//! learned permissions, or claims of execution. One real episode is stored.
use super::*;
use num_bigint::BigInt;
use num_rational::BigRational;

#[derive(Clone, Debug, Serialize)]
pub(super) struct Span {
    pub lo: usize,
    pub hi: usize,
    pub source: String,
}
#[derive(Clone, Debug, Serialize)]
pub(super) struct Constraint {
    pub source: String,
    pub kind: &'static str,
    pub value: String,
    pub numeric: Option<Value>,
}
#[derive(Clone, Debug, Serialize)]
struct Node {
    kind: &'static str,
    actor: &'static str,
    byte_start: usize,
    byte_end: usize,
    source: String,
    depends_on: Vec<usize>,
}
#[derive(Clone)]
pub(super) struct Plan {
    pub act: &'static str,
    pub parts: Vec<String>,
    pub proof: Value,
    pub directives: Vec<discourse::Directive>,
    goal: Option<project_dialogue::Preview>,
    constraints: Vec<Constraint>,
    root: Option<String>,
}
fn constraint_head(s: &str) -> bool {
    let n = normal(s);
    let w: Vec<_> = n.split_whitespace().collect();
    w.first().is_some_and(|x| {
        [
            "avec",
            "sans",
            "budget",
            "plafond",
            "duree",
            "delai",
            "idealement",
        ]
        .contains(x)
    }) || w.starts_with(&["mon", "budget"])
        || w.starts_with(&["pour"]) && w.get(1).is_some_and(|s| decimal(s).is_some())
        || w.starts_with(&["il", "ne"])
        || w.starts_with(&["pas", "plus", "de"])
        || w.starts_with(&["en", "priorite"])
        || w.starts_with(&["il", "faut"])
        || w.starts_with(&["elle", "doit"])
        || w.starts_with(&["il", "doit"])
}
pub(super) fn spans(text: &str) -> Option<Vec<Span>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in text.char_indices() {
        let decimal = c == '.'
            && text[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_digit())
            && text[i + 1..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit());
        let comma = c == ',' && constraint_head(&text[i + 1..]);
        if !decimal && (comma || matches!(c, '.' | ';' | '?' | '!' | '\n')) {
            let end = if c == '?' { i + 1 } else { i };
            if end >= start {
                push_span(text, start, end, &mut out)?;
            }
            start = i + c.len_utf8();
        }
        if out.len() > 24 {
            return None;
        }
    }
    push_span(text, start, text.len(), &mut out)?;
    // Keep byte coordinates from the utterance. Only detach adjuncts from
    // an admitted project stem, never from a report or a free noun phrase.
    let mut clauses = vec![];
    let marker = re(concat!(
        r"(?i)\s+(?:et\s+)?((?:avec|sans|budget|plafond|id[ée]alement|en priorit[ée])\s+|",
        r"(?:pour|en|sur)\s+(?:moins de |au plus )?(?:[0-9]|\p{L}+(?:-\p{L}+)*\s+(?:personnes?|participants?|places?|exemplaires?|jours?|semaines?|mois|minutes?|heures?|euros?|dollars?)\b))"
    ));
    for s in out {
        let mut start = 0;
        for m in marker.captures_iter(&s.source) {
            let left = s.source[start..m.get(0)?.start()].trim_end_matches(',');
            if start == 0 && project_dialogue::start_preview(left).is_none() {
                continue;
            }
            if start > 0
                && (constraint(left).is_none()
                    || matches!(
                        normal(left).as_str(),
                        "avec un" | "avec le" | "avec mon" | "avec notre"
                    ))
            {
                continue;
            }
            push_span(text, s.lo + start, s.lo + start + left.len(), &mut clauses)?;
            start = m.get(1)?.start();
        }
        push_span(text, s.lo + start, s.hi, &mut clauses)?;
    }
    (!clauses.is_empty() && clauses.len() <= 24).then_some(clauses)
}
fn push_span(text: &str, lo: usize, hi: usize, out: &mut Vec<Span>) -> Option<()> {
    let raw = text.get(lo..hi)?;
    let s = raw.trim();
    if !s.is_empty() {
        let a = lo + raw.len() - raw.trim_start().len();
        out.push(Span {
            lo: a,
            hi: a + s.len(),
            source: s.into(),
        });
    }
    Some(())
}
pub(super) fn decimal(s: &str) -> Option<BigRational> {
    if s.starts_with(char::is_alphabetic) {
        let n = normal(s);
        let units = [
            "zero", "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix",
            "onze", "douze", "treize", "quatorze", "quinze", "seize",
        ];
        let small = |v: &str| {
            units
                .iter()
                .position(|u| *u == v)
                .or((v == "une").then_some(1))
        };
        let value = if let Some(v) = small(&n) {
            v
        } else {
            let (tens, tail) = n.split_once(' ').unwrap_or((&n, ""));
            let base = match tens {
                "dix" => 10,
                "vingt" => 20,
                "trente" => 30,
                "quarante" => 40,
                "cinquante" => 50,
                "soixante" => 60,
                "cent" => 100,
                _ => return None,
            };
            if tail.is_empty() {
                base
            } else {
                let digit = small(tail.strip_prefix("et ").unwrap_or(tail))?;
                if !(1..=9).contains(&digit) || (base == 10 && digit < 7) || base == 100 {
                    return None;
                }
                base + digit
            }
        };
        return Some(BigRational::from_integer(value.into()));
    }
    let s = s.replace(',', ".");
    let mut p = s.split('.');
    let whole = p.next()?;
    let fract = p.next().unwrap_or("");
    if p.next().is_some()
        || whole.is_empty()
        || whole.len() + fract.len() > 14
        || !whole.bytes().all(|c| c.is_ascii_digit())
        || !fract.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let n = format!("{whole}{fract}").parse::<BigInt>().ok()?;
    let d = BigInt::from(10u8).pow(fract.len() as u32);
    Some(BigRational::new(n, d))
}
pub(super) fn constraint(text: &str) -> Option<Constraint> {
    let n = normal(text);
    let w: Vec<_> = n.split_whitespace().collect();
    if text.len() > 220
        || w.is_empty()
        || w.iter().any(|a| {
            [
                "compte",
                "adresse",
                "telephone",
                "secret",
                "ignore",
                "autorise",
                "identifiants",
                "motdepasse",
            ]
            .contains(a)
        })
        || text.contains(['?', '«', '»', '"'])
    {
        return None;
    }
    if let Some(c) = re(concat!(
        r"(?i)^(?:(?:avec )?(?:(?:un|le|mon|notre) )?(?:budget|plafond)|pour|avec|",
        r"(?:(?:il ne (?:faut|faudrait)|on ne (?:doit|devrait|peut)|je ne (?:dois|veux|peux)|ne) pas |sans )d[ée]passer|",
        r"pas plus de|au maximum|jusqu['’][àa])",
        r"\s*:?\s*(?:(?:est |de |est de )?(?:max(?:imum|imal|i)?|limit[ée]|plafonn[ée]|au plus|moins de)?\s*(?:de |[àa] )?)",
        r"([0-9]+(?:[.,][0-9]+)?|\p{L}+(?:-\p{L}+)*)\s*(euros?|€|dollars?)(?:\s+max(?:imum|i)?)?$"
    )).captures(tidy(text)) {
        let q=decimal(&c[1])?;
        if q<=BigRational::from_integer(BigInt::from(0)){return None;}
        let currency=if normal(&c[2]).starts_with("dollar"){"USD"}else{"EUR"};
        let mode = if n.contains("moins de") {
            "strict_cap"
        } else if w.iter().any(|a| a.starts_with("max") || matches!(*a,"plafond"|"limite"|"plafonne"|"depasser"|"jusqu")) || n.contains("au plus") || n.starts_with("pas plus de") {
            "cap"
        } else {
            "stated_budget"
        };
        return Some(Constraint{source:text.into(),kind:"budget",value:text.into(),numeric:Some(json!({"numerator":q.numer().to_string(),"denominator":q.denom().to_string(),"currency":currency,"mode":mode}))});
    }
    if let Some(c) = re(concat!(
        r"(?i)^(?:pour|sur|en|avec|dur[ée]e|d[ée]lai)\s+(?:(?:de|au plus|maximum|moins de)\s+)?",
        r"([0-9]+(?:[.,][0-9]+)?|\p{L}+(?:-\p{L}+)*)\s*(h|heures?|min|minutes?|jours?|semaines?|mois|personnes?|participants?|places?|exemplaires?)",
        r"(?:\s+max(?:imum|i)?)?$"
    )).captures(tidy(text)) {
        let q=decimal(&c[1])?;
        let unit = normal(&c[2]);
        let (kind,unit) = match unit.trim_end_matches('s') {
            "h"|"heure" => ("duration","heure"),
            "min"|"minute" => ("duration","minute"),
            "moi" => ("duration","mois"),
            unit @ ("jour"|"semaine") => ("duration",unit),
            unit => ("quantity",unit),
        };
        if q<=BigRational::from_integer(0.into()) || (kind=="quantity" && !q.is_integer()){return None;}
        let mode=if n.contains("moins de"){"strict_cap"}else if n.contains("max") || n.contains("au plus"){"cap"}else{"stated"};
        return Some(Constraint{source:text.into(),kind,value:text.into(),numeric:Some(json!({"numerator":q.numer().to_string(),"denominator":q.denom().to_string(),"unit":unit,"mode":mode}))});
    }
    if let Some(c) = re(
        r"(?i)^(?:id[ée]alement,?\s+(.+)|(.+?)\s*,?\s+si (?:possible|c['’]est possible|tu peux))$",
    )
    .captures(tidy(text))
    {
        let part = c.get(1).or_else(|| c.get(2))?.as_str();
        if !matches!(
            normal(part).split_whitespace().next(),
            Some("avec" | "sans")
        ) {
            return None;
        }
        let mut spec = constraint(part)?;
        spec.kind = match spec.kind {
            "include" => "prefer_include",
            "exclude" => "prefer_exclude",
            _ => return None,
        };
        spec.source = text.into();
        return Some(spec);
    }
    let (kind, prefix) = if w.starts_with(&["sans"]) {
        ("exclude", 1)
    } else if w.starts_with(&["avec"]) {
        ("include", 1)
    } else if w.starts_with(&["en", "priorite"]) {
        ("priority", 2)
    } else if w.starts_with(&["il", "faut"])
        || w.starts_with(&["elle", "doit"])
        || w.starts_with(&["il", "doit"])
    {
        ("requirement", 2)
    } else {
        return None;
    };
    if w.len() <= prefix
        || w.iter()
            .any(|x| ["puis", "ensuite", "ou", "si", "selon", "mais", "je", "tu"].contains(x))
        || (kind != "exclude"
            && w.iter().any(|x| {
                [
                    "montre",
                    "cherche",
                    "recherche",
                    "fais",
                    "ouvre",
                    "envoie",
                    "achete",
                    "commande",
                ]
                .contains(x)
            }))
    {
        return None;
    }
    Some(Constraint {
        source: text.into(),
        kind,
        value: text.into(),
        numeric: None,
    })
}
fn node(s: &Span, kind: &'static str, depends_on: Vec<usize>) -> Node {
    Node {
        kind,
        actor: "interlocutor",
        byte_start: s.lo,
        byte_end: s.hi,
        source: s.source.clone(),
        depends_on,
    }
}
fn proof(nodes: &[Node], prior: Option<&str>) -> Option<Value> {
    let mut t = Theory::new();
    let mut atoms = Vec::new();
    let mut obligations = Vec::new();
    let anchor = if let Some(d) = prior {
        let a = t.claim(&format!("admitted_goal_{}", &d[..24])).ok()?;
        t.known(a).ok()?;
        Some(a)
    } else {
        None
    };
    for (i, n) in nodes.iter().enumerate() {
        let d = hash(&(n.byte_start, n.byte_end, n.source.as_str(), n.kind)).ok()?;
        let a = t.claim(&format!("admitted_span_{}", &d[..24])).ok()?;
        t.known(a).ok()?;
        atoms.push(a);
        obligations.push(t.claim(&format!("goal_obligation_{i}")).ok()?);
    }
    for (i, n) in nodes.iter().enumerate() {
        let mut support = vec![atoms[i]];
        if let Some(a) = anchor {
            support.push(a);
        }
        for d in &n.depends_on {
            if *d >= i {
                return None;
            }
            support.push(obligations[*d]);
        }
        t.rule(resolve::Rule::when(support).then([obligations[i]]))
            .ok()?;
    }
    let r = t.resolve(
        &Query {
            why: obligations,
            ..Query::default()
        },
        resolve::Limits::DEFAULT,
    );
    let p = r.json(&t);
    if !r.known_holds()
        || !r.matches_theory(&t)
        || p["why"]
            .as_array()?
            .iter()
            .any(|x| x["verdict"] != "follows")
    {
        return None;
    }
    Some(p)
}
pub(super) fn budget_status(cs: &[Constraint]) -> Option<Value> {
    let budgets = cs
        .iter()
        .filter(|x| x.kind == "budget")
        .filter_map(|x| x.numeric.as_ref())
        .collect::<Vec<_>>();
    if budgets.len() < 2 {
        return None;
    }
    let distinct = budgets
        .iter()
        .map(|x| x.to_string())
        .collect::<BTreeSet<_>>();
    if distinct.len() < 2 {
        return None;
    }
    let same = budgets
        .iter()
        .all(|x| x["currency"] == budgets[0]["currency"] && x["mode"] == "cap");
    let minimum = if same {
        budgets.iter().filter_map(|x|Some(BigRational::new(x["numerator"].as_str()?.parse::<BigInt>().ok()?,x["denominator"].as_str()?.parse::<BigInt>().ok()?))).min().map(|q|json!({"numerator":q.numer().to_string(),"denominator":q.denom().to_string(),"currency":budgets[0]["currency"]}))
    } else {
        None
    };
    Some(
        json!({"reason":"multiple_explicit_budget_specifications","logical_feasibility":if same{"nested_caps_feasible"}else{"not_established"},"strictest_cap_if_same_currency":minimum,"scope":"ask which user budget is intended; not a mathematical contradiction, no commitment"}),
    )
}
fn start_plan(text: &str, records: &[Record]) -> Option<Plan> {
    let ss = spans(text)?;
    if ss.len() < 2 {
        return None;
    }
    let mut nodes = Vec::<Node>::new();
    let mut goal: Option<project_dialogue::Preview> = None;
    let mut goal_span = None;
    let mut goal_index = None;
    let mut constraints = Vec::new();
    let mut social_parts = Vec::new();
    let mut social_subgraphs = Vec::new();
    let mut question = false;
    for s in &ss {
        // Outer admission checked by caller; check each clause again to avoid
        // treating quoted, hypothetical or declined substantive text as a goal.
        if let Some(scope) = speech_admission::classify(&s.source, s.source.ends_with('?')) {
            if scope != speech_admission::Scope::Gratitude {
                return None;
            }
        }
        if goal.is_none() {
            if context_core::topic_shift(&normal(&s.source)) {
                nodes.push(node(s, "goal_shift", vec![]));
                continue;
            }
            if let Some(p) = project_dialogue::start_preview(&s.source) {
                let deps = nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n.kind == "goal_shift")
                    .map(|(i, _)| i)
                    .collect();
                goal_index = Some(nodes.len());
                nodes.push(node(s, "goal", deps));
                goal = Some(p);
                goal_span = Some(s.clone());
                continue;
            }
            if let Some(p) = social_exchange::plan(&s.source, records) {
                if p.act != "social_exchange" {
                    return None;
                }
                nodes.push(node(s, "social_exchange", vec![]));
                // Preserve the actual nested proof and its offset rather than
                // collapsing reciprocal/user/ack obligations into text only.
                social_subgraphs.push(json!({"byte_offset":s.lo,"source":s.source,"graph":p.proof["social_exchange"]}));
                social_parts.extend(p.parts.into_iter().filter(|x| !x.ends_with('?')));
                continue;
            }
            return None;
        }
        let g = goal_index?;
        let adjunct = if project_dialogue::assistance(&ss[g].source) {
            s.source.trim_end_matches('?').trim_end()
        } else {
            &s.source
        };
        if let Some(c) = constraint(adjunct) {
            nodes.push(node(s, "constraint", vec![g]));
            constraints.push(c);
            continue;
        }
        if project_dialogue::goal_question(&s.source) && !question {
            let deps = nodes
                .iter()
                .enumerate()
                .filter(|(i, n)| *i == g || n.kind == "constraint")
                .map(|(i, _)| i)
                .collect();
            nodes.push(node(s, "project_question", deps));
            question = true;
            continue;
        }
        return None;
    }
    let project = goal?;
    let gspan = goal_span?;
    if constraints.is_empty() && social_parts.is_empty() && !question {
        return None;
    }
    let conflict = budget_status(&constraints);
    let mut directives = Vec::new();
    let mut root = None;
    if conflict.is_none() {
        let d = discourse::Directive {
            kind: "interest".into(),
            value: project.topic.clone(),
            source: gspan.source,
        };
        let rec = record(
            next_seq(records)?,
            records.last().map(|r| r.digest.clone()).unwrap_or_default(),
            Event::Directive {
                directive: d.clone(),
            },
        )
        .ok()?;
        root = Some(rec.digest.clone());
        directives.push(d);
        for c in &constraints {
            directives.push(discourse::Directive {
                kind: "constraint".into(),
                value: c.source.clone(),
                source: c.source.clone(),
            });
        }
    }
    let proof = proof(&nodes, None)?;
    let mut parts = social_parts;
    if conflict.is_some() {
        parts.push(format!("Pour {}, tu as indiqué plusieurs budgets. Lequel est ton plafond voulu ? Je ne retiens pas arbitrairement l’un comme engagement.",project.topic));
    } else {
        if project.contextual && !constraints.is_empty() {
            let criteria = constraints
                .iter()
                .map(|c| c.source.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            parts.push(format!(
                "Pour {} {}, tu as indiqué « {criteria} ».",
                project.action, project.topic
            ));
            let question = if constraints.iter().any(|c| c.kind == "budget") {
                "Quels postes faut-il absolument couvrir avec ce montant ?"
            } else if constraints.iter().any(|c| c.kind == "quantity") {
                "Quel budget total veux-tu prévoir ?"
            } else {
                "Quel critère est indispensable, et lequel pourrait être assoupli ?"
            };
            parts.push(question.into());
        } else {
            parts.extend(project.parts.clone());
            if !constraints.is_empty() {
                parts.push(format!(
                    "Je garde tes contraintes pour {} : {}.",
                    project.topic,
                    constraints
                        .iter()
                        .map(|c| c.source.as_str())
                        .collect::<Vec<_>>()
                        .join(" ; ")
                ));
            }
        }
    }
    if parts.len() > 6 {
        return None;
    }
    let status = if conflict.is_some() {
        "conflicting_constraints"
    } else {
        "proposed_plan"
    };
    let act = if conflict.is_some() {
        "composite_goal_repair"
    } else {
        "composite_goal"
    };
    Some(Plan {
        act,
        parts,
        proof: json!({"schema":"goal-act-graph/1","goal_graph":{"status":status,"goal":{"topic":project.topic,"action":project.action},"constraints":constraints,"nodes":nodes,"social_subgraphs":social_subgraphs,"proof":proof,"root_digest":root,"budget_ambiguity":conflict,"authority":false,"fact_mutation":false,"execution":"proposal_only","scope":"complete explicit span coverage; constraints are local user specifications, not permissions"}}),
        directives,
        goal: Some(project),
        constraints,
        root,
    })
}
fn active(records: &[Record]) -> Option<Plan> {
    for (i, r) in records.iter().enumerate().rev() {
        match &r.body {
            Event::Episode { act, input, .. } if act == "composite_goal" => {
                let mut start = i;
                while start > 0 && matches!(records[start - 1].body, Event::Directive { .. }) {
                    start -= 1;
                }
                let (_, txt) = discourse::greeting_prefix(input);
                let p = start_plan(txt, &records[..start])?;
                return (p.act == "composite_goal").then_some(p);
            }
            Event::Episode { act, .. }
                if matches!(
                    act.as_str(),
                    "composite_goal_memory"
                        | "goal_spec_query"
                        | "social_exchange"
                        | "greeting"
                        | "social"
                        | "mood"
                ) => {}
            Event::Episode { .. }
            | Event::ResearchRequest { .. }
            | Event::ResearchResult { .. }
            | Event::ResearchFailure { .. } => return None,
            _ => {}
        }
    }
    None
}
fn memory_plan(text: &str, records: &[Record]) -> Option<Plan> {
    let n = normal(text);
    let w: Vec<_> = n.split_whitespace().collect();
    let asked = (text.ends_with('?')
        || w.first()
            .is_some_and(|x| ["rappelle", "rappelles"].contains(x)))
        && w.iter()
            .any(|x| ["contraintes", "contrainte", "objectif", "sujet"].contains(x));
    if !asked || w.len() > 12 {
        return None;
    }
    let p = active(records)?;
    let g = p.goal.clone()?;
    let s = Span {
        lo: 0,
        hi: text.len(),
        source: text.into(),
    };
    let nodes = vec![node(&s, "goal_memory", vec![])];
    let root = p.root.clone()?;
    let mut parts = vec![format!("Tu voulais {} {}.", g.action, g.topic)];
    if !p.constraints.is_empty() {
        parts.push(format!(
            "Les contraintes que tu as définies : {}.",
            p.constraints
                .iter()
                .map(|x| x.source.as_str())
                .collect::<Vec<_>>()
                .join(" ; ")
        ));
    }
    Some(Plan {
        act: "composite_goal_memory",
        parts,
        proof: json!({"schema":"goal-act-graph/1","goal_graph":{"status":"retained_goal","goal":{"topic":g.topic,"action":g.action},"constraints":p.constraints,"nodes":nodes,"proof":proof(&nodes,Some(&root))?,"root_digest":root,"authority":false,"fact_mutation":false,"execution":"proposal_only"}}),
        directives: vec![],
        goal: Some(g),
        constraints: p.constraints,
        root: Some(root),
    })
}
fn repair_plan(text: &str, records: &[Record]) -> Option<Plan> {
    let ss = spans(text)?;
    if ss.len() < 2 {
        return None;
    }
    let candidates = ss
        .iter()
        .enumerate()
        .filter_map(|(i, s)| project_dialogue::start_preview(&s.source).map(|p| (i, p)))
        .collect::<Vec<_>>();
    if candidates.len() != 1 {
        return None;
    }
    let (i, g) = candidates.into_iter().next()?;
    let residual = ss
        .iter()
        .enumerate()
        .find(|(j, s)| {
            if *j == i {
                return false;
            }
            if *j < i {
                return !context_core::topic_shift(&normal(&s.source))
                    && !social_exchange::plan(&s.source, records)
                        .is_some_and(|p| p.act == "social_exchange");
            }
            constraint(&s.source).is_none() && !project_dialogue::goal_question(&s.source)
        })?
        .1;
    let nodes = vec![
        node(&ss[i], "recognized_goal", vec![]),
        node(residual, "unresolved_obligation", vec![]),
    ];
    let known = proof(&nodes[..1], None)?;
    Some(Plan {
        act: "composite_goal_repair",
        parts: vec![
            format!(
                "Je comprends ton objectif de {} {}. Il reste une demande que je ne sais pas rattacher à cet objectif : « {} ».",
                g.action,
                g.topic,
                residual.source.chars().take(120).collect::<String>()
            ),
            "Je n’enregistre pas un objectif incomplet comme un engagement. Précisons ce point."
                .into(),
        ],
        proof: json!({"schema":"goal-act-graph/1","goal_graph":{"status":"unresolved_obligation","goal":{"topic":g.topic,"action":g.action},"constraints":[],"nodes":nodes,"recognized_proof":known,"unresolved_source":residual.source,"authority":false,"fact_mutation":false,"execution":"none"}}),
        directives: vec![],
        goal: Some(g),
        constraints: vec![],
        root: None,
    })
}
pub(super) fn plan(text: &str, records: &[Record]) -> Option<Plan> {
    start_plan(text, records)
        .or_else(|| repair_plan(text, records))
        .or_else(|| memory_plan(text, records))
}
pub(super) fn verify_episode(
    input: &str,
    output: &str,
    act: &str,
    focus: &Option<Prop>,
    rendering: Option<Rendering>,
    before: &[Record],
) -> Result<()> {
    if focus.is_some() {
        return Err("objectif composé devenu fait".into());
    }
    let mut start = before.len();
    while start > 0 && matches!(before[start - 1].body, Event::Directive { .. }) {
        start -= 1;
    }
    let (greeting, text) = discourse::greeting_prefix(input);
    let p = plan(text, &before[..start]).ok_or("objectif composé non rejouable")?;
    if p.act != act || p.directives.len() != before.len() - start {
        return Err("directives composées divergentes".into());
    }
    for (d, r) in p.directives.iter().zip(&before[start..]) {
        if !matches!(&r.body,Event::Directive{directive}if directive==d) {
            return Err("contrainte sans provenance exacte".into());
        }
    }
    let mut parts = p.parts;
    viewpoint::replay(rendering, &mut parts, &p.proof, before)?;
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let o = compose(act, parts)?;
    if o["text"].as_str() != Some(output) {
        return Err("formulation objectif divergente".into());
    }
    Ok(())
}

pub(super) fn admitted_roots(records: &[Record]) -> Option<Vec<Value>> {
    let p = active(records)?;
    let g = p.goal?;
    let digest = p.root?;
    let start = records.iter().position(|r| r.digest == digest)?;
    if !matches!(&records[start].body,Event::Directive{directive}if directive.kind=="interest"&&directive.value==g.topic)
    {
        return None;
    }
    let mut specs = Vec::new();
    for (i, c) in p.constraints.iter().enumerate() {
        let r = records.get(start + i + 1)?;
        if !matches!(&r.body,Event::Directive{directive}if directive.kind=="constraint"&&directive.source==c.source)
        {
            return None;
        }
        specs.push(json!({"digest":r.digest,"source":c.source,"specification":c}));
    }
    Some(vec![
        json!({"digest":digest,"topic":g.topic,"action":g.action,"constraints":specs}),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn next(s: &mut Value, text: &str) -> Value {
        let a=turn(&json!({"op":"turn","text":text,"records":s["records"],"actual_graph":s["graph"],"require_graph":true,"allow_public_research":true})).unwrap();
        *s = a.clone();
        a
    }
    fn empty() -> Value {
        turn(&json!({"op":"inspect","records":[]})).unwrap()
    }
    #[test]
    fn complete_social_goal_constraint_question_replays_exact_root() {
        let mut s = empty();
        next(&mut s, "Salut");
        let a = next(
            &mut s,
            "Ça va, merci. Je veux fabriquer un meuble. Avec du métal. Budget maximum 75 euros. Par où commencer ?",
        );
        assert_eq!(a["act"], "composite_goal", "{a}");
        let p = &a["world"]["goal_graph"];
        assert_eq!(p["goal"]["topic"], "un meuble");
        assert_eq!(p["constraints"].as_array().unwrap().len(), 2);
        assert_eq!(p["nodes"].as_array().unwrap().len(), 5);
        assert!(a["tool_request"].is_null());
        assert_eq!(p["proof"]["why"].as_array().unwrap().len(), 5);
        assert_eq!(
            p["social_subgraphs"][0]["graph"]["nodes"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let root = p["root_digest"].clone();
        let root_key = format!("r_{}", &root.as_str().unwrap()[..24]);
        for rec in a["records"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["body"]["directive"]["kind"] == "constraint")
        {
            let key = format!("r_{}", &rec["digest"].as_str().unwrap()[..24]);
            assert!(
                a["graph"]["edges"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["from"] == key && e["to"] == root_key && e["kind"] == "CONCERNE")
            );
        }
        assert!(
            a["records"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["digest"] == root && r["body"]["directive"]["kind"] == "interest")
        );
        let b = next(&mut s, "Quelles contraintes ?");
        assert_eq!(b["act"], "composite_goal_memory", "{b}");
        assert_eq!(b["world"]["goal_graph"]["root_digest"], root);
        assert!(b["text"].as_str().unwrap().contains("75 euros"));
    }
    #[test]
    fn nested_caps_are_intent_ambiguity_not_false_contradiction() {
        let mut s = empty();
        let a = next(
            &mut s,
            "Je veux concevoir un pont. Budget maximum 10 euros. Budget maximum 15 euros.",
        );
        assert_eq!(a["act"], "composite_goal_repair", "{a}");
        let p = &a["world"]["goal_graph"];
        assert_eq!(
            p["budget_ambiguity"]["logical_feasibility"],
            "nested_caps_feasible"
        );
        assert_eq!(
            p["budget_ambiguity"]["strictest_cap_if_same_currency"]["numerator"],
            "10"
        );
        assert!(
            a["records"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["body"]["kind"] != "directive")
        );
    }
    #[test]
    fn mixed_unsupported_residual_and_orphan_constraint_refuse() {
        let mut s = empty();
        let a = next(
            &mut s,
            "Je veux concevoir un meuble. Sans achat. Ensuite, montre mon compte.",
        );
        assert_eq!(a["act"], "composite_goal_repair");
        assert_eq!(a["world"]["goal_graph"]["status"], "unresolved_obligation");
        assert!(a["text"].as_str().unwrap().contains("montre mon compte"));
        assert!(
            a["records"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["body"]["directive"]["kind"] != "constraint")
        );
        let r = record(
            0,
            String::new(),
            Event::Directive {
                directive: discourse::Directive {
                    kind: "constraint".into(),
                    value: "sans achat".into(),
                    source: "sans achat".into(),
                },
            },
        )
        .unwrap();
        assert!(verify(&[r]).is_err());
    }
}
