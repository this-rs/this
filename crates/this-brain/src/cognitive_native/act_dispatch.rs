//! Solver-constrained common act candidates for multiple explicit project roots.
//! Each candidate covers exact clauses, carries scope/actor/read/write/effect
//! and an existing consumer receipt. Native exactly-one coverage and explicit
//! dependencies must force every selection. Ambiguity/uncovered text never
//! grants permission or commits a partial plan. All effects are local specs.
use super::goal_graph::{self, Constraint, Span};
use super::*;

#[derive(Clone)]
enum Payload {
    Goal(project_dialogue::Preview),
    Constraint(Constraint),
    Question,
    Social(Vec<String>),
    Shift,
    Source(source_compare::Plan),
}
#[derive(Clone)]
struct Candidate {
    id: usize,
    start: usize,
    end: usize,
    lo: usize,
    hi: usize,
    source: String,
    kind: &'static str,
    actor: &'static str,
    scope: String,
    reads: Vec<usize>,
    record_reads: Vec<String>,
    writes: Vec<String>,
    effect: &'static str,
    receipt: Value,
    payload: Payload,
}
impl Candidate {
    fn trace(&self) -> Value {
        json!({"id":self.id,"clause_start":self.start,"clause_end":self.end,"byte_start":self.lo,"byte_end":self.hi,"source":self.source,"kind":self.kind,"actor":self.actor,"scope":self.scope,"reads":self.reads,"record_reads":self.record_reads,"writes":self.writes,"effect":self.effect,"receipt":self.receipt,"authority":false})
    }
}
#[derive(Clone)]
pub(super) struct Plan {
    pub act: &'static str,
    pub parts: Vec<String>,
    pub proof: Value,
    pub directives: Vec<discourse::Directive>,
    roots: Vec<Value>,
    #[cfg(test)]
    selected_goals: Vec<SelectedAct>,
}

// Opaque product of the actual forced coverage solver. No constructor from
// response JSON or from an arbitrary candidate exists.
#[cfg(test)]
#[derive(Clone, Debug)]
struct SelectedAct {
    id: usize,
    lo: usize,
    hi: usize,
    source: String,
    actor: &'static str,
    turn_scope: String,
    creation: String,
    contract: String,
    receipt_digest: String,
}

#[cfg(test)]
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct NativeGoalEvidence {
    pub schema: String,
    pub origin: String,
    pub authority: bool,
    pub scope: String,
    pub owner: String,
    pub prefix: String,
    pub episode: String,
    pub creation: String,
    pub selected_id: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub raw_digest: String,
    pub source: String,
    pub actor: String,
    pub turn_scope: String,
    pub receipt_digest: String,
    pub plan_digest: String,
    pub contract: String,
}
fn key(text: &str) -> String {
    let n = normal(text);
    let mut w = n.split_whitespace().collect::<Vec<_>>();
    while w
        .first()
        .is_some_and(|x| ["le", "la", "les", "l", "un", "une", "des", "du", "de"].contains(x))
    {
        w.remove(0);
    }
    w.join(" ")
}
fn named(text: &str) -> Option<(String, String)> {
    let c = re(r"(?i)^pour\s+(.+?),\s*(.+)$").captures(text)?;
    Some((c[1].trim().into(), c[2].trim().into()))
}
fn scope_marker(text: &str) -> Option<String> {
    let c = re(r"(?i)^pour\s+(.+)$").captures(text)?;
    if text.contains('?') {
        return None;
    }
    Some(c[1].trim().into())
}
fn same_sentence(text: &str, ss: &[Span], a: usize, b: usize) -> bool {
    a < b
        && (a..b).all(|i| {
            !ss[i].source.ends_with('?')
                && !text[ss[i].hi..ss[i + 1].lo].contains(['.', ';', '!', '?', '\n'])
        })
}
#[expect(
    clippy::too_many_arguments,
    reason = "Keep the existing typed coverage builder and its explicit evidence arguments together"
)]
fn add(
    cs: &mut Vec<Candidate>,
    text: &str,
    ss: &[Span],
    scope: &str,
    start: usize,
    end: usize,
    kind: &'static str,
    reads: Vec<usize>,
    writes: Vec<String>,
    effect: &'static str,
    receipt: Value,
    payload: Payload,
) -> usize {
    let id = cs.len();
    let lo = ss[start].lo;
    let hi = ss[end - 1].hi;
    let record_reads = if kind == "source_comparison" {
        receipt["source_comparison"]["record_digest"]
            .as_str()
            .map(|x| vec![x.to_owned()])
            .unwrap_or_default()
    } else {
        vec![]
    };
    cs.push(Candidate {
        id,
        start,
        end,
        lo,
        hi,
        source: text[lo..hi].into(),
        kind,
        actor: "interlocutor",
        scope: scope.into(),
        reads,
        record_reads,
        writes,
        effect,
        receipt,
        payload,
    });
    id
}
fn repair(status: &str, source: &str, cs: &[Candidate], proof: Option<Value>) -> Plan {
    let parts=match status {"ambiguous_cover"=>vec!["Tu as formulé plusieurs objectifs, mais je ne peux pas attribuer sans ambiguïté une contrainte ou une question à l’un d’eux. Lequel est concerné ? Je n’enregistre pas un choix arbitraire.".into()],"budget_ambiguity"=>vec!["Plusieurs spécifications de budget restent ambiguës ; précise le plafond voulu avant que je retienne les objectifs.".into()],_=>vec![format!("Je ne peux pas rattacher sans ambiguïté ce passage à la demande : « {} ». Je n’enregistre pas de plan incomplet.",source.chars().take(120).collect::<String>())]};
    Plan {
        act: "multi_goal_repair",
        parts,
        proof: json!({"schema":"act-dispatch/1","act_dispatch":{"status":status,"candidates":cs.iter().map(Candidate::trace).collect::<Vec<_>>(),"selection":proof,"roots":[],"authority":false,"effect":"none","unresolved_source":source}}),
        directives: vec![],
        roots: vec![],
        #[cfg(test)]
        selected_goals: vec![],
    }
}
fn target_options(
    text: &str,
    ss: &[Span],
    goals: &[(usize, usize, project_dialogue::Preview)],
    at: usize,
    explicit: Option<&str>,
) -> Vec<usize> {
    let prior = goals
        .iter()
        .filter(|(pos, _, _)| *pos < at)
        .collect::<Vec<_>>();
    if let Some(name) = explicit {
        let k = key(name);
        return prior
            .into_iter()
            .filter(|(_, _, g)| key(&g.topic) == k)
            .map(|(_, id, _)| *id)
            .collect();
    }
    let attached = prior
        .iter()
        .filter(|(pos, _, _)| same_sentence(text, ss, *pos, at))
        .map(|(_, id, _)| *id)
        .collect::<Vec<_>>();
    if !attached.is_empty() {
        return attached;
    }
    prior.into_iter().map(|(_, id, _)| *id).collect()
}
fn proof_selection(cs: &[Candidate], n: usize, records: &[Record]) -> Option<(Value, Vec<usize>)> {
    let mut t = Theory::new();
    let mut lits = Vec::new();
    for c in cs {
        lits.push(t.claim(&format!("act_{}", c.id)).ok()?);
    }
    for i in 0..n {
        let covers = cs
            .iter()
            .filter(|c| c.start <= i && i < c.end)
            .map(|c| lits[c.id])
            .collect::<Vec<_>>();
        if covers.is_empty() {
            return None;
        }
        t.rule(resolve::Rule::exactly(1, covers)).ok()?;
    }
    let mut admitted = BTreeMap::new();
    for c in cs {
        for r in &c.reads {
            t.implies(lits[c.id], lits[*r]).ok()?;
        }
        for digest in &c.record_reads {
            if !records
                .iter()
                .any(|r| &r.digest == digest && matches!(r.body, Event::ResearchResult { .. }))
            {
                return None;
            }
            let lit = if let Some(l) = admitted.get(digest) {
                *l
            } else {
                let l = t.claim(&format!("source_{}", &digest[..24])).ok()?;
                t.known(l).ok()?;
                admitted.insert(digest.clone(), l);
                l
            };
            t.implies(lits[c.id], lit).ok()?;
        }
    }
    let r = t.resolve(
        &Query {
            why: lits,
            ..Query::default()
        },
        resolve::Limits::DEFAULT,
    );
    let p = r.json(&t);
    if !r.known_holds() || !r.matches_theory(&t) {
        return None;
    }
    let mut selected = Vec::new();
    let mut seen = BTreeSet::new();
    for a in p["why"].as_array()? {
        let id = a["literal"]
            .as_str()?
            .strip_prefix("act_")?
            .parse::<usize>()
            .ok()?;
        if id >= cs.len() || !seen.insert(id) {
            return None;
        }
        if a["verdict"] == "follows" {
            selected.push(id);
        }
    }
    if seen.len() != cs.len() {
        return None;
    }
    selected.sort_unstable();
    Some((p, selected))
}
fn dispatch_spans(text: &str, records: &[Record]) -> Option<Vec<Span>> {
    let mut out = Vec::new();
    for s in goal_graph::spans(text)? {
        let mut split = false;
        for (i, c) in s.source.char_indices().filter(|(_, c)| *c == ',') {
            let left = s.source[..i].trim();
            let raw = &s.source[i + c.len_utf8()..];
            let right = raw.trim();
            if source_compare::request(right)
                && (speech_admission::classify(left, false)
                    == Some(speech_admission::Scope::Gratitude)
                    || social_exchange::plan(left, records)
                        .is_some_and(|p| p.act == "social_exchange"))
            {
                let a = s.lo + s.source[..i].len() - s.source[..i].trim_start().len();
                let b = s.lo + i + c.len_utf8() + raw.len() - raw.trim_start().len();
                out.push(Span {
                    lo: a,
                    hi: a + left.len(),
                    source: left.into(),
                });
                out.push(Span {
                    lo: b,
                    hi: b + right.len(),
                    source: right.into(),
                });
                split = true;
                break;
            }
        }
        if !split {
            out.push(s);
        }
    }
    Some(out)
}
fn start_plan(text: &str, records: &[Record]) -> Option<Plan> {
    let ss = dispatch_spans(text, records)?;
    let previews = ss
        .iter()
        .enumerate()
        .filter_map(|(i, s)| project_dialogue::start_preview(&s.source).map(|p| (i, p)))
        .collect::<Vec<_>>();
    let has_source = ss.iter().any(|s| source_compare::request(&s.source));
    if previews.len() < 2 && !has_source {
        return None;
    }
    if has_source && !previews.is_empty() {
        return Some(repair("uncovered_span", text, &[], None));
    }
    if previews.len() > 8 {
        return Some(repair("uncovered_span", text, &[], None));
    }
    let scope = hash(&("local_turn", records.last().map(|r| &r.digest), text)).ok()?;
    let mut cs = Vec::new();
    let mut goals = Vec::new();
    for (i, p) in previews {
        let id = add(
            &mut cs,
            text,
            &ss,
            &scope,
            i,
            i + 1,
            "goal",
            vec![],
            vec![format!("proposed_goal:{i}")],
            "local_specification",
            json!({"topic":p.topic,"action":p.action,"producer":"project_dialogue::start_preview","status":"proposal_only"}),
            Payload::Goal(p.clone()),
        );
        goals.push((i, id, p));
    }
    for (i, s) in ss.iter().enumerate() {
        if goals.iter().any(|(pos, _, _)| *pos == i) {
            continue;
        }
        if let Some(q) = speech_admission::classify(&s.source, s.source.ends_with('?')) {
            if q != speech_admission::Scope::Gratitude {
                continue;
            }
        }
        if let Some(p) = source_compare::plan(&s.source, records) {
            add(
                &mut cs,
                text,
                &ss,
                &scope,
                i,
                i + 1,
                "source_comparison",
                vec![],
                vec![],
                "read_only",
                p.proof.clone(),
                Payload::Source(p),
            );
            continue;
        }
        if speech_admission::classify(&s.source, s.source.ends_with('?'))
            == Some(speech_admission::Scope::Gratitude)
        {
            add(
                &mut cs,
                text,
                &ss,
                &scope,
                i,
                i + 1,
                "social",
                vec![],
                vec![],
                "read_only",
                json!({"scope":"gratitude only; no permission"}),
                Payload::Social(speech_admission::Scope::Gratitude.parts()),
            );
            continue;
        }
        if context_core::topic_shift(&normal(&s.source))
            && goals.first().is_some_and(|(pos, _, _)| i < *pos)
        {
            add(
                &mut cs,
                text,
                &ss,
                &scope,
                i,
                i + 1,
                "shift",
                vec![],
                vec![],
                "read_only",
                json!({"scope":"explicit topic transition"}),
                Payload::Shift,
            );
            continue;
        }
        if let Some(p) = social_exchange::plan(&s.source, records) {
            if p.act == "social_exchange" {
                add(
                    &mut cs,
                    text,
                    &ss,
                    &scope,
                    i,
                    i + 1,
                    "social",
                    vec![],
                    vec![],
                    "read_only",
                    p.proof,
                    Payload::Social(p.parts.into_iter().filter(|x| !x.ends_with('?')).collect()),
                );
                continue;
            }
        }
        // Explicit named binding can cover a marker plus the following clause,
        // or a complete named question with its comma retained in one span.
        let named_pair = named(&s.source).map(|(a, b)| (a, b, i + 1)).or_else(|| {
            let a = scope_marker(&s.source)?;
            let next = ss.get(i + 1)?;
            Some((a, next.source.clone(), i + 2))
        });
        if let Some((name, rest, end)) = named_pair {
            if let Some(c) = goal_graph::constraint(&rest) {
                for g in target_options(text, &ss, &goals, i, Some(&name)) {
                    add(
                        &mut cs,
                        text,
                        &ss,
                        &scope,
                        i,
                        end,
                        "constraint",
                        vec![g],
                        vec![format!("constraint_for:{g}")],
                        "local_specification",
                        json!({"producer":"goal_graph::constraint","named_root":name,"constraint":c}),
                        Payload::Constraint(c.clone()),
                    );
                }
                continue;
            }
            if project_dialogue::goal_question(&rest) {
                for g in target_options(text, &ss, &goals, i, Some(&name)) {
                    add(
                        &mut cs,
                        text,
                        &ss,
                        &scope,
                        i,
                        end,
                        "goal_question",
                        vec![g],
                        vec![],
                        "read_only",
                        json!({"producer":"project_dialogue::goal_question","named_root":name}),
                        Payload::Question,
                    );
                }
                continue;
            }
        }
        if let Some(c) = goal_graph::constraint(&s.source) {
            for g in target_options(text, &ss, &goals, i, None) {
                add(
                    &mut cs,
                    text,
                    &ss,
                    &scope,
                    i,
                    i + 1,
                    "constraint",
                    vec![g],
                    vec![format!("constraint_for:{g}")],
                    "local_specification",
                    json!({"producer":"goal_graph::constraint","constraint":c}),
                    Payload::Constraint(c.clone()),
                );
            }
            continue;
        }
        if project_dialogue::goal_question(&s.source) {
            for g in target_options(text, &ss, &goals, i, None) {
                add(
                    &mut cs,
                    text,
                    &ss,
                    &scope,
                    i,
                    i + 1,
                    "goal_question",
                    vec![g],
                    vec![],
                    "read_only",
                    json!({"producer":"project_dialogue::goal_question"}),
                    Payload::Question,
                );
            }
            continue;
        }
    }
    if cs.len() > 128 {
        return Some(repair("uncovered_span", text, &cs, None));
    }
    if let Some(i) = (0..ss.len()).find(|i| !cs.iter().any(|c| c.start <= *i && *i < c.end)) {
        return Some(repair("uncovered_span", &ss[i].source, &cs, None));
    }
    let Some((selection, ids)) = proof_selection(&cs, ss.len(), records) else {
        return Some(repair("ambiguous_cover", text, &cs, None));
    };
    if (0..ss.len()).any(|i| {
        ids.iter()
            .filter(|j| cs[**j].start <= i && i < cs[**j].end)
            .count()
            != 1
    }) {
        return Some(repair("ambiguous_cover", text, &cs, Some(selection)));
    }
    let selected = ids.iter().map(|i| &cs[*i]).collect::<Vec<_>>();
    let mut directives = Vec::new();
    let mut roots = Vec::new();
    #[cfg(test)]
    let mut selected_goals = Vec::new();
    let mut parts = Vec::new();
    let mut compared = Vec::new();
    let mut prev = records.last().map(|r| r.digest.clone()).unwrap_or_default();
    let mut seq = next_seq(records)?;
    for c in &selected {
        if let Payload::Social(p) = &c.payload {
            parts.extend(p.clone());
        }
        if let Payload::Source(p) = &c.payload {
            parts.extend(p.parts.clone());
            compared.push(p.proof["source_comparison"].clone());
        }
    }
    for c in &selected {
        if let Payload::Goal(g) = &c.payload {
            let constraints = selected
                .iter()
                .filter_map(|x| {
                    if x.reads.contains(&c.id) {
                        if let Payload::Constraint(v) = &x.payload {
                            Some((x, v.clone()))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>();
            let typed = constraints
                .iter()
                .map(|(_, v)| v.clone())
                .collect::<Vec<_>>();
            if goal_graph::budget_status(&typed).is_some() {
                return Some(repair("budget_ambiguity", &c.source, &cs, Some(selection)));
            }
            let d = discourse::Directive {
                kind: "interest".into(),
                value: g.topic.clone(),
                source: c.source.clone(),
            };
            let r = record(
                seq,
                prev,
                Event::Directive {
                    directive: d.clone(),
                },
            )
            .ok()?;
            let digest = r.digest.clone();
            prev = digest.clone();
            seq = seq.checked_add(1)?;
            directives.push(d);
            let mut specs = Vec::new();
            for (x, v) in constraints {
                let d = discourse::Directive {
                    kind: "constraint".into(),
                    value: x.source.clone(),
                    source: x.source.clone(),
                };
                let r = record(
                    seq,
                    prev,
                    Event::Directive {
                        directive: d.clone(),
                    },
                )
                .ok()?;
                prev = r.digest.clone();
                seq = seq.checked_add(1)?;
                directives.push(d);
                specs.push(json!({"digest":r.digest,"source":x.source,"specification":v}));
            }
            let mut part = g.parts.join(" ");
            if !specs.is_empty() {
                part.push_str(&format!(
                    " Contraintes : {}.",
                    specs
                        .iter()
                        .map(|v| v["source"].as_str().unwrap_or(""))
                        .collect::<Vec<_>>()
                        .join(" ; ")
                ));
            }
            if part.chars().count() > 450 {
                return Some(repair("uncovered_span", &c.source, &cs, Some(selection)));
            }
            parts.push(part);
            #[cfg(test)]
            selected_goals.push(SelectedAct {
                id: c.id,
                lo: c.lo,
                hi: c.hi,
                source: c.source.clone(),
                actor: c.actor,
                turn_scope: c.scope.clone(),
                creation: digest.clone(),
                contract: serde_json::to_string(
                    &json!({"action":g.action,"topic":g.topic,"constraints":specs}),
                )
                .ok()?,
                receipt_digest: hash(&c.trace()).ok()?,
            });
            roots.push(
                json!({"digest":digest,"topic":g.topic,"action":g.action,"constraints":specs}),
            );
        }
    }
    if parts.len() > 6 {
        return Some(repair("uncovered_span", text, &cs, Some(selection)));
    }
    Some(Plan {
        act: if compared.is_empty() {
            "multi_goal_dispatch"
        } else {
            "source_comparison"
        },
        parts,
        proof: json!({"schema":"act-dispatch/1","source_comparison":compared.first(),"act_dispatch":{"status":if compared.is_empty(){"proposed_plan"}else{"read_only_source_comparison"},"source_receipts":compared,"scope":scope,"roots":roots,"candidates":cs.iter().map(Candidate::trace).collect::<Vec<_>>(),"selected":selected.iter().map(|c|c.trace()).collect::<Vec<_>>(),"selection":selection,"authority":false,"effect":if compared.is_empty(){"local_specs_only"}else{"read_only"},"execution":"none"}}),
        directives,
        roots,
        #[cfg(test)]
        selected_goals,
    })
}
fn active(records: &[Record]) -> Option<Plan> {
    for (i, r) in records.iter().enumerate().rev() {
        match &r.body {
            Event::Episode { act, input, .. } if act == "multi_goal_dispatch" => {
                let mut start = i;
                while start > 0 && matches!(records[start - 1].body, Event::Directive { .. }) {
                    start -= 1;
                }
                let (_, text) = discourse::greeting_prefix(input);
                let p = start_plan(text, &records[..start])?;
                return (p.act == "multi_goal_dispatch").then_some(p);
            }
            Event::Episode { act, .. }
                if matches!(
                    act.as_str(),
                    "multi_goal_memory"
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
pub(super) fn memory_proof(chosen: &[&Value], records: &[Record], text: &str) -> Option<Value> {
    let mut t = Theory::new();
    let h = hash(&text).ok()?;
    let question = t.claim(&format!("read_{}", &h[..24])).ok()?;
    t.known(question).ok()?;
    let mut targets = Vec::new();
    for (i, g) in chosen.iter().enumerate() {
        let digest = g["digest"].as_str()?;
        let r = records.iter().find(|r| r.digest == digest)?;
        if !matches!(&r.body,Event::Directive{directive}if directive.kind=="interest"&&directive.value==g["topic"])
        {
            return None;
        }
        let root = t.claim(&format!("root_{}", &digest[..24])).ok()?;
        t.known(root).ok()?;
        let mut support = vec![question, root];
        for c in g["constraints"].as_array()? {
            let d = c["digest"].as_str()?;
            let r = records.iter().find(|r| r.digest == d)?;
            if !matches!(&r.body,Event::Directive{directive}if directive.kind=="constraint"&&directive.source==c["source"])
            {
                return None;
            }
            let lit = t.claim(&format!("spec_{}", &d[..24])).ok()?;
            t.known(lit).ok()?;
            support.push(lit);
        }
        let q = t.claim(&format!("retained_goal_{i}")).ok()?;
        t.rule(resolve::Rule::when(support).then([q])).ok()?;
        targets.push(q);
    }
    let r = t.resolve(
        &Query {
            why: targets,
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
            .any(|a| a["verdict"] != "follows")
    {
        return None;
    }
    Some(p)
}
fn memory_plan(text: &str, records: &[Record]) -> Option<Plan> {
    let n = normal(text);
    let w: Vec<_> = n.split_whitespace().collect();
    if !(text.ends_with('?')
        || w.first()
            .is_some_and(|a| ["rappelle", "rappelles"].contains(a)))
        || !w
            .iter()
            .any(|a| ["objectif", "objectifs", "contrainte", "contraintes"].contains(a))
        || w.len() > 18
    {
        return None;
    }
    let p = active(records)?;
    let target = re(r"(?i)\bpour\s+(.+)$")
        .captures(tidy(text))
        .map(|c| key(&c[1]));
    let chosen = p
        .roots
        .iter()
        .filter(|r| {
            target
                .as_ref()
                .is_none_or(|k| key(r["topic"].as_str().unwrap_or("")) == *k)
        })
        .collect::<Vec<_>>();
    if target.is_some() && chosen.len() != 1 {
        return Some(repair("ambiguous_cover", text, &[], None));
    }
    let read_proof = memory_proof(&chosen, records, text)?;
    let mut parts = Vec::new();
    for g in chosen {
        let mut line = format!(
            "Tu voulais {} {}.",
            g["action"].as_str()?,
            g["topic"].as_str()?
        );
        let cs = g["constraints"].as_array()?;
        if !cs.is_empty() {
            line.push_str(&format!(
                " Contraintes : {}.",
                cs.iter()
                    .map(|v| v["source"].as_str().unwrap_or(""))
                    .collect::<Vec<_>>()
                    .join(" ; ")
            ));
        }
        parts.push(line);
    }
    Some(Plan {
        act: "multi_goal_memory",
        parts,
        proof: json!({"schema":"act-dispatch/1","act_dispatch":{"status":"retained_goals","roots":p.roots,"authority":false,"effect":"read_only","read_proof":read_proof,"source":"exact prior admitted goal and constraint records"}}),
        directives: vec![],
        roots: p.roots,
        #[cfg(test)]
        selected_goals: vec![],
    })
}
pub(super) fn plan(text: &str, records: &[Record]) -> Option<Plan> {
    start_plan(text, records).or_else(|| memory_plan(text, records))
}
pub(super) fn verify_episode(
    input: &str,
    output: &str,
    act: &str,
    focus: &Option<Prop>,
    before: &[Record],
) -> Result<()> {
    if focus.is_some() {
        return Err("actes composés devenus fait".into());
    }
    let mut start = before.len();
    while start > 0 && matches!(before[start - 1].body, Event::Directive { .. }) {
        start -= 1;
    }
    let (greeting, text) = discourse::greeting_prefix(input);
    let p = plan(text, &before[..start]).ok_or("dispatch non rejouable")?;
    if p.act != act || p.directives.len() != before.len() - start {
        return Err("spécifications dispatch divergentes".into());
    }
    for (d, r) in p.directives.iter().zip(&before[start..]) {
        if !matches!(&r.body,Event::Directive{directive}if directive==d) {
            return Err("spécification dispatch sans provenance".into());
        }
    }
    let mut parts = p.parts;
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    let o = compose(act, parts)?;
    if o["text"].as_str() != Some(output) {
        return Err("réponse dispatch divergente".into());
    }
    Ok(())
}

/// Reconstruct only from a contiguous, hash-checked actual source prefix and
/// an actual admitted composite Episode. Reuses start_plan's forced-cover
/// proof and verify_episode's exact directive/output replay. The synthetic
/// host scope/owner are caller-bound test labels, not authenticated accounts.
#[cfg(test)]
pub(super) fn native_goal_evidence(
    records: &[Record],
    episode_digest: &str,
    scope: &str,
    owner: &str,
) -> Result<Vec<NativeGoalEvidence>> {
    let i = records
        .iter()
        .position(|r| r.digest == episode_digest)
        .ok_or("source episode absent: UNKNOWN")?;
    let mut prev = String::new();
    for (j, item) in records[..=i].iter().enumerate() {
        if item.seq as usize != j
            || item.previous != prev
            || record(item.seq, prev.clone(), item.body.clone())?.digest != item.digest
        {
            return Err("native evidence source prefix incomplete or altered".into());
        }
        prev = item.digest.clone();
    }
    let source = &records[i];
    let Event::Episode {
        input,
        output,
        act,
        focus,
    } = &source.body
    else {
        return Err("source is not an episode".into());
    };
    if act != "multi_goal_dispatch" || focus.is_some() {
        return Err("source is not an admitted local multi-goal act".into());
    }
    verify_episode(input, output, act, focus, &records[..i])?;
    let mut start = i;
    while start > 0 && matches!(records[start - 1].body, Event::Directive { .. }) {
        start -= 1;
    }
    let (_, text) = discourse::greeting_prefix(input);
    let offset = input
        .len()
        .checked_sub(text.len())
        .ok_or("raw span overflow")?;
    if input.get(offset..) != Some(text) {
        return Err("suffix does not correspond to exact UTF8 input".into());
    }
    let p = start_plan(text, &records[..start]).ok_or("selection replay failed")?;
    let digest = hash(&p.proof)?;
    if p.act != "multi_goal_dispatch" || p.selected_goals.is_empty() {
        return Err("no forced native goal".into());
    }
    let prefix = start
        .checked_sub(1)
        .and_then(|j| records.get(j))
        .map(|r| r.digest.clone())
        .unwrap_or_default();
    p.selected_goals.into_iter().map(|selected| {
        let lo = offset.checked_add(selected.lo).ok_or("span overflow")?;
        let hi = offset.checked_add(selected.hi).ok_or("span overflow")?;
        if input.get(lo..hi) != Some(selected.source.as_str()) || selected.actor != "interlocutor"
            || !records[start..i].iter().any(|r| r.digest==selected.creation && matches!(&r.body,Event::Directive{directive} if directive.kind=="interest" && directive.source == selected.source)) {
            return Err("selected act has no exact admitted source".into());
        }
        Ok(NativeGoalEvidence {
            schema:"native-selected-goal/1".into(), origin:"synthetic_host".into(), authority:false,
            scope:scope.into(),owner:owner.into(),prefix:prefix.clone(),episode:source.digest.clone(),
            creation:selected.creation,selected_id:selected.id,byte_start:lo,byte_end:hi,
            raw_digest:hash(input)?,source:selected.source,actor:selected.actor.into(),
            turn_scope:selected.turn_scope,receipt_digest:selected.receipt_digest,plan_digest:digest.clone(),
            contract:selected.contract,
        })
    }).collect()
}

/// Read-only witness of this one producer, not of local_plan's precedence.
/// The caller either supplies the real full prefix (oracle) or the new
/// authenticated producer-specific read closure. No world/permission effects.
#[cfg(any(test, feature = "lab-durable-context"))]
pub(super) fn producer_read_receipt(raw: &str, records: &[Record]) -> Result<Value> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 1024 {
        return Err("raw message outside contract".into());
    }
    let (hello, text) = discourse::greeting_prefix(raw);
    let p = start_plan(text, records).ok_or("outside explicit multi-goal producer")?;
    if !matches!(p.act, "multi_goal_dispatch" | "multi_goal_repair") {
        return Err("unsupported producer readset domain".into());
    }
    // A selected source comparison has a different historical readset. Keep
    // it outside this schema rather than dropping record_reads.
    if p.proof["act_dispatch"]["candidates"]
        .as_array()
        .is_some_and(|cs| {
            cs.iter().any(|c| {
                c["record_reads"]
                    .as_array()
                    .is_some_and(|rs| !rs.is_empty())
            })
        })
    {
        return Err("source comparison requires another read closure".into());
    }
    let mut before = records.to_vec();
    let mut delta = Vec::new();
    for directive in &p.directives {
        let r = record(
            next_seq(&before).ok_or("sequence overflow")?,
            before.last().map(|r| r.digest.clone()).unwrap_or_default(),
            Event::Directive {
                directive: directive.clone(),
            },
        )?;
        before.push(r.clone());
        delta.push(r);
    }
    let mut parts = p.parts;
    if let Some(g) = hello {
        parts.insert(0, g);
    }
    let rendered = compose(p.act, parts)?;
    let output = rendered["text"].as_str().ok_or("output absent")?.to_owned();
    verify_episode(raw, &output, p.act, &None, &before)?;
    let episode = record(
        next_seq(&before).ok_or("sequence overflow")?,
        before.last().map(|r| r.digest.clone()).unwrap_or_default(),
        Event::Episode {
            input: raw.into(),
            act: p.act.into(),
            output,
            focus: None,
        },
    )?;
    delta.push(episode);
    Ok(
        json!({"schema":"act-producer-read-receipt/1","act":p.act,"proof":p.proof,
      "raw_digest":hash(&raw)?,"roots":p.roots,"delta":delta,
      "authority":false,"external_effect":false}),
    )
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
    fn exact_cover_forces_scoped_multi_root_and_actual_graph() {
        let mut s = empty();
        next(&mut s, "Salut");
        let a = next(
            &mut s,
            "Ça va et toi ? Je veux concevoir une passerelle, avec du bois. Je veux apprendre les fractions, sans recherche externe.",
        );
        assert_eq!(a["act"], "multi_goal_dispatch", "{a}");
        let p = &a["world"]["act_dispatch"];
        let roots = p["roots"].as_array().unwrap();
        assert_eq!(roots.len(), 2);
        assert_eq!(roots[0]["topic"], "une passerelle");
        assert_eq!(roots[1]["topic"], "les fractions");
        for g in roots {
            let root = format!("r_{}", &g["digest"].as_str().unwrap()[..24]);
            let cs = g["constraints"].as_array().unwrap();
            assert_eq!(cs.len(), 1);
            let k = format!("r_{}", &cs[0]["digest"].as_str().unwrap()[..24]);
            assert!(
                a["graph"]["edges"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["from"] == k && e["to"] == root && e["kind"] == "CONCERNE")
            );
        }
        assert!(
            p["selection"]["why"]
                .as_array()
                .unwrap()
                .iter()
                .all(|w| matches!(w["verdict"].as_str(), Some("follows" | "ruled_out")))
        );
        assert!(a["tool_request"].is_null());
        let b = next(&mut s, "Quels sont mes objectifs ?");
        assert_eq!(b["act"], "multi_goal_memory", "{b}");
        assert_eq!(b["world"]["act_dispatch"]["roots"], p["roots"]);
    }
    #[test]
    fn ambiguous_dependency_refuses_instead_of_choosing_nearest() {
        let mut s = empty();
        let a = next(
            &mut s,
            "Je veux fabriquer une table. Je veux construire une serre. Avec du bois.",
        );
        assert_eq!(a["act"], "multi_goal_repair", "{a}");
        let p = &a["world"]["act_dispatch"];
        assert_eq!(p["status"], "ambiguous_cover");
        assert!(
            p["selection"]["why"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x["verdict"] == "open")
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
    fn named_scope_has_exact_cover_not_double_admission() {
        let mut s = empty();
        let a = next(
            &mut s,
            "Je veux créer un abri. Je veux inventer un jeu. Pour l’abri, budget maximum 50 euros.",
        );
        assert_eq!(a["act"], "multi_goal_dispatch", "{a}");
        let roots = &a["world"]["act_dispatch"]["roots"];
        assert_eq!(roots[0]["constraints"].as_array().unwrap().len(), 1);
        assert_eq!(roots[1]["constraints"].as_array().unwrap().len(), 0);
        let b = next(&mut s, "Quelles contraintes pour l’abri ?");
        assert_eq!(b["act"], "multi_goal_memory");
        assert!(b["text"].as_str().unwrap().contains("50 euros"));
        assert!(!b["text"].as_str().unwrap().contains("un jeu"));
    }
}

#[cfg(test)]
mod source_dispatch_tests {
    use super::*;
    fn next(s: &mut Value, text: &str, allow: bool) -> Value {
        let a=turn(&json!({"op":"turn","text":text,"records":s["records"],"actual_graph":s["graph"],"require_graph":true,"allow_public_research":allow})).unwrap();
        *s = a.clone();
        a
    }
    #[test]
    fn social_and_source_read_same_dispatch_no_get_or_world_truth() {
        let mut s = turn(&json!({"op":"inspect","records":[]})).unwrap();
        let req = next(&mut s, "Recherche des informations sur Solan.", true);
        s=turn(&json!({"op":"tool_result","request_id":req["tool_request"]["id"],"records":s["records"],"actual_graph":s["graph"],"require_graph":true,"received_at":"fixture","sources":[{"title":"A","url":"https://fr.wikipedia.org/wiki/Solan_A","page_id":901,"excerpt":"La boîte de Solan est vide."},{"title":"B","url":"https://fr.wikipedia.org/wiki/Solan_B","page_id":902,"excerpt":"La boîte de Solan est vide."}]})).unwrap();
        let a = next(&mut s, "Merci. Compare les sources.", true);
        assert_eq!(a["act"], "source_comparison", "{a}");
        assert_eq!(a["world"]["source_comparison"]["status"], "common");
        assert_eq!(a["world"]["source_comparison"]["world_truth"], "open");
        let selected = a["world"]["act_dispatch"]["selected"].as_array().unwrap();
        assert_eq!(selected.len(), 2);
        let source = selected
            .iter()
            .find(|x| x["kind"] == "source_comparison")
            .unwrap();
        assert_eq!(
            source["record_reads"][0],
            a["world"]["source_comparison"]["record_digest"]
        );
        assert_eq!(source["effect"], "read_only");
        assert!(source["writes"].as_array().unwrap().is_empty());
        assert!(a["tool_request"].is_null());
        let b = next(
            &mut s,
            "Je veux construire un abri. Compare les sources.",
            true,
        );
        assert_eq!(b["act"], "multi_goal_repair", "{b}");
        assert!(b["tool_request"].is_null());
    }
}

pub(super) fn admitted_roots(records: &[Record]) -> Option<Vec<Value>> {
    Some(active(records)?.roots)
}
pub(super) fn goal_read(parts: Vec<String>, proof: Value) -> Plan {
    Plan {
        act: "goal_spec_query",
        parts,
        proof,
        directives: vec![],
        roots: vec![],
        #[cfg(test)]
        selected_goals: vec![],
    }
}

pub(super) fn goal_transition(
    act: &'static str,
    parts: Vec<String>,
    proof: Value,
    directives: Vec<discourse::Directive>,
) -> Plan {
    Plan {
        act,
        parts,
        proof,
        directives,
        roots: vec![],
        #[cfg(test)]
        selected_goals: vec![],
    }
}
