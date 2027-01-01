//! Versioned local goal specification transitions, derived from existing
//! immutable Directive and Episode records. No schema migration or tool rights.
mod binding;
pub(super) mod continuation;
mod ellipsis;
#[cfg(test)]
mod flows;
pub(super) mod options;
use super::goal_graph::Constraint;
use super::*;

#[derive(Clone)]
struct State {
    roots: Vec<Value>,
    anchor: String,
    changed: bool,
}
#[derive(Clone)]
enum Op {
    Add(Constraint),
    Replace(Constraint),
    Remove(String),
    Propose(String),
    Read(bool),
}
struct Mutation {
    root: usize,
    removed: Vec<String>,
    added: Option<Constraint>,
    status: &'static str,
}
fn digression(act: &str) -> bool {
    act.starts_with("grounding_v4_")
        || act.starts_with("grounding_v5_")
        || act.starts_with("grounding_v6_")
        || act.starts_with("grounding_v7_")
        || act.starts_with("grounding_v8_")
        || act.starts_with("grounding_v9_")
        || act.starts_with("grounding_v10_")
        || act.starts_with("grounding_v11_")
        || act.starts_with("grounding_v12_")
        || matches!(
            act,
            "social_exchange"
                | "social"
                | "greeting"
                | "mood"
                | "social_recall"
                | "social_continue"
                | "self_model"
                | "self_model_typed"
                | "personal_memory_typed"
                | "observe"
                | "rapport"
                | "grounding_inform"
                | "grounding_recall"
                | "grounding_ask"
                | "grounding_v3_inform"
                | "grounding_v3_recall"
                | "grounding_v3_ask"
                | "grounding_v3_resumed"
                | "grounding_v3_reserve"
        )
}
// Traverse only transparent turns. A completed answer, a change of topic
// or a new operation closes a pending question even if its words recur.
pub(super) fn prior_turn(records: &[Record]) -> Option<(&Record, &[Record])> {
    let mut resolved = 0;
    for (i, r) in records.iter().enumerate().rev() {
        match &r.body {
            Event::Episode { act, .. } if act == "grounding_v3_resumed" => {
                resolved += 1;
                continue;
            }
            Event::OpenQuestion { .. } if resolved > 0 => {
                resolved -= 1;
                continue;
            }
            Event::Episode { act, .. } if digression(act) => continue,
            Event::Observation { .. } | Event::Retract { .. } => continue,
            Event::Episode { .. } => return Some((r, &records[..i])),
            _ => return None,
        }
    }
    None
}
pub(super) fn context_preserved(act: &str) -> bool {
    digression(act)
        || matches!(
            act,
            "goal_revision"
                | "goal_revision_read"
                | "goal_revision_repair"
                | "goal_revision_proposal"
                | "goal_spec_query"
                | "multi_goal_memory"
                | "composite_goal_memory"
                | "project_followup"
                | "project_memory"
                | "scope_declined"
                | "scope_reported"
                | "scope_mention"
                | "scope_unresolved"
                | "scope_hypothetical"
                | "goal_change"
                | "goal_continue"
                | "goal_simulate"
                | "goal_ask"
        )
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
fn object(c: &Constraint) -> String {
    let n = normal(&c.value);
    let rest = n.split_once(' ').map(|(_, x)| x).unwrap_or("");
    key(rest)
}
fn spec_object(c: &Value) -> Option<String> {
    let n = normal(c["specification"]["value"].as_str()?);
    Some(key(n.split_once(' ').map(|(_, x)| x).unwrap_or("")))
}
// A correction can quote only a delta or an omitted unit. Retain the
// original utterance as provenance but recall the evaluated quantity.
pub(super) fn description(c: &Value) -> Option<&str> {
    let ordinal=c["specification"]["kind"].as_str().is_some_and(|k|k.starts_with("prefer_"))
        && c["source"].as_str().is_some_and(|s|re(r"^(?:retiens|garde|gardons|je retiens) (?:le|la) (?:premier|premiere|second|seconde|deuxieme)(?: option)?$").is_match(&normal(s)));
    if ordinal
        || c["specification"]["numeric"].is_object() && c["source"] == c["specification"]["source"]
    {
        c["specification"]["value"].as_str()
    } else {
        c["source"].as_str()
    }
}
fn direct(text: &str) -> Option<(Option<String>, Op)> {
    if text.len() > 220 || text.contains([';', '«', '»', '"', '\n']) {
        return None;
    }
    let t = tidy(text);
    let (name, rest) = if let Some(c) = re(r"(?i)^pour\s+([^,]+),\s*(.+)$").captures(t) {
        (Some(c[1].to_owned()), c[2].to_owned())
    } else {
        (None, t.to_owned())
    };
    let n = normal(&rest);
    let w = n.split_whitespace().collect::<Vec<_>>();
    if text.trim().ends_with('?') {
        if w.len() <= 12
            && w.iter().any(|a| ["contrainte", "contraintes"].contains(a))
            && w.iter().all(|a| {
                [
                    "quelles",
                    "quelle",
                    "quels",
                    "sont",
                    "etaient",
                    "etait",
                    "mes",
                    "nos",
                    "les",
                    "la",
                    "contrainte",
                    "contraintes",
                    "avant",
                    "actuelles",
                    "actuelle",
                    "actuellement",
                    "retenues",
                    "retenu",
                    "avons",
                    "nous",
                    "que",
                    "as",
                    "tu",
                    "garde",
                    "souviens",
                    "te",
                    "de",
                ]
                .contains(a)
            })
        {
            return Some((
                name,
                Op::Read(w.contains(&"avant") || w.contains(&"etaient") || w.contains(&"etait")),
            ));
        }
        if let Some(c) = re(r"(?i)^(?:et si|si)\s+on\s+(.+)$").captures(&rest) {
            return Some((name, Op::Propose(c[1].to_owned())));
        }
        return None;
    }
    if let Some(c) =
        re(r"(?i)^(?:une autre id[ée]e serait|on pourrait aussi)\s+(.+)$").captures(&rest)
    {
        return Some((name, Op::Propose(c[1].to_owned())));
    }
    if let Some(c) =
        re(r"(?i)^(?:retire|supprime|enlève|enleve)\s+la\s+contrainte\s+(?:sur|de)\s+(.+)$")
            .captures(&rest)
    {
        return Some((name, Op::Remove(key(&c[1]))));
    }
    let change = re(r"(?i)^(?:finalement|plutôt|plutot|en fait|correction),?\s+(.+)$")
        .captures(&rest)
        .map(|c| c[1].to_owned());
    let src = change.as_deref().unwrap_or(&rest);
    // Reuse the native typed constraint parser. No generic imperative is a spec.
    let c = goal_graph::constraint(src).or_else(|| {
        let c=re(r"(?i)^(?:(je\s+pr[ée]f[èe]re|je\s+voudrais|j['’]aimerais|je veux)\s+)?([ée]viter?|exclu(?:s|re)|inclu(?:s|re)|ajoute[rz]?|privil[ée]gie|avec|sans)\s+(.+)$").captures(src)?;
        let mode=if ["evite","eviter","exclus","exclure","sans"].contains(&normal(&c[2]).as_str()) {"sans"} else {"avec"};
        let mut spec=goal_graph::constraint(&format!("{mode} {}",&c[3]))?;
        if c.get(1).is_some_and(|s| normal(s.as_str())=="je prefere") || normal(&c[2])=="privilegie" {
            spec.kind=match spec.kind {"include"=>"prefer_include","exclude"=>"prefer_exclude",_=>return None};
        }
        spec.source=src.to_owned();Some(spec)
    })?;
    Some((
        name,
        if change.is_some() {
            Op::Replace(c)
        } else {
            Op::Add(c)
        },
    ))
}
fn mutate(roots: &[Value], name: Option<&str>, op: &Op) -> Option<Mutation> {
    let r = goal_reasoning::pick(name, roots)?;
    let i = roots.iter().position(|x| std::ptr::eq(x, r))?;
    let specs = r["constraints"].as_array()?;
    let mut removed = Vec::new();
    let mut added = None;
    let status = match op {
        Op::Add(c) | Op::Replace(c) => {
            let new = object(c);
            let exact = specs
                .iter()
                .filter(|v| {
                    v["specification"]["kind"] == c.kind
                        && spec_object(v).as_deref() == Some(new.as_str())
                })
                .collect::<Vec<_>>();
            // Budget dimension is one explicit selected cap; textual amount is not identity.
            let conflicting = specs
                .iter()
                .filter(|v| {
                    let k = v["specification"]["kind"].as_str().unwrap_or("");
                    (k == "budget" && c.kind == "budget")
                        || (k == c.kind
                            && (k == "duration"
                                || k == "quantity"
                                    && c.numeric.as_ref().is_some_and(|n| {
                                        n["unit"] == v["specification"]["numeric"]["unit"]
                                    })))
                        || (["include", "exclude", "prefer_include", "prefer_exclude"].contains(&k)
                            && ["include", "exclude", "prefer_include", "prefer_exclude"]
                                .contains(&c.kind)
                            && k != c.kind
                            && spec_object(v).as_deref() == Some(new.as_str()))
                })
                .collect::<Vec<_>>();
            if exact.len() == 1
                && (exact[0]["source"] == c.source
                    || (c.numeric.is_none() && exact[0]["specification"]["kind"] == c.kind))
            {
                "already_present"
            } else if matches!(op, Op::Replace(_)) {
                let targets = if conflicting.is_empty() {
                    exact
                } else {
                    conflicting
                };
                if targets.len() != 1 {
                    "ambiguous_replacement"
                } else {
                    removed.push(targets[0]["digest"].as_str()?.to_owned());
                    added = Some(c.clone());
                    "replaced"
                }
            } else if !conflicting.is_empty() || !exact.is_empty() {
                "conflicting_requirement"
            } else {
                added = Some(c.clone());
                "added"
            }
        }
        Op::Remove(k) => {
            let matches = specs
                .iter()
                .filter(|v| spec_object(v).as_deref() == Some(k.as_str()))
                .collect::<Vec<_>>();
            if matches.len() != 1 {
                "ambiguous_removal"
            } else {
                removed.push(matches[0]["digest"].as_str()?.to_owned());
                "removed"
            }
        }
        _ => return None,
    };
    Some(Mutation {
        root: i,
        removed,
        added,
        status,
    })
}
fn spec_directive(c: &Constraint) -> discourse::Directive {
    discourse::Directive {
        kind: "constraint".into(),
        value: c.source.clone(),
        source: c.source.clone(),
    }
}
fn apply_mutation(
    s: &mut State,
    m: &Mutation,
    added_record: Option<&Record>,
    revision: &str,
) -> Option<()> {
    if !matches!(m.status, "added" | "removed" | "replaced") {
        return None;
    }
    let r = s.roots.get_mut(m.root)?;
    let old = r["constraints"].as_array()?.clone();
    let prev = r["version"].as_str()?.to_owned();
    let mut next = old.clone();
    next.retain(|v| !m.removed.iter().any(|d| v["digest"] == *d));
    if let Some(c) = &m.added {
        let rec = added_record?;
        if !matches!(&rec.body,Event::Directive{directive}if *directive==spec_directive(c)) {
            return None;
        }
        next.push(json!({"digest":rec.digest,"source":c.source,"specification":c}));
    } else if added_record.is_some() {
        return None;
    }
    let history = r["history"].as_array_mut()?;
    history.push(json!({"version":prev,"constraints":old}));
    r["constraints"] = json!(next);
    r["version"] = json!(revision);
    s.changed = true;
    Some(())
}
fn snapshot(records: &[Record]) -> Option<State> {
    let mut anchor = None;
    let mut changed = false;
    for (i, r) in records.iter().enumerate().rev() {
        match &r.body {
            Event::Episode { act, .. }
                if matches!(
                    act.as_str(),
                    "project_plan" | "composite_goal" | "multi_goal_dispatch"
                ) =>
            {
                anchor = Some((i, act.as_str()));
                break;
            }
            Event::Episode { act, .. } if context_preserved(act) => {
                if digression(act) || act.starts_with("goal_") || act.starts_with("scope_") {
                    changed = true;
                }
            }
            Event::Episode { .. }
            | Event::ResearchRequest { .. }
            | Event::ResearchResult { .. }
            | Event::ResearchFailure { .. } => return None,
            _ => {}
        }
    }
    let (i, act) = anchor?;
    let prefix = &records[..=i];
    let anchor = records[i].digest.clone();
    let mut roots = match act {
        "project_plan" => project_dialogue::admitted_roots(prefix)?,
        "composite_goal" => goal_graph::admitted_roots(prefix)?,
        _ => act_dispatch::admitted_roots(prefix)?,
    };
    for r in &mut roots {
        r["version"] = json!(anchor);
        r["history"] = json!([]);
    }
    let mut s = State {
        roots,
        anchor,
        changed,
    };
    for j in i + 1..records.len() {
        if let Event::Episode { act, input, .. } = &records[j].body {
            if matches!(act.as_str(), "goal_revision" | "goal_change") {
                let (_, t) = discourse::greeting_prefix(input);
                let (name, op) = if act == "goal_change" {
                    // A change has one directive immediately before the episode.
                    continuation::change(t, records.get(..j.checked_sub(1)?)?, &s.roots)?
                } else {
                    direct(t)?
                };
                let m = mutate(&s.roots, name.as_deref(), &op)?;
                let added = if m.added.is_some() {
                    records.get(j.checked_sub(1)?)
                } else {
                    None
                };
                apply_mutation(&mut s, &m, added, &records[j].digest)?;
            }
        }
    }
    Some(s)
}
pub(super) fn versioned_roots(records: &[Record]) -> Option<(Vec<Value>, String)> {
    let s = snapshot(records)?;
    Some((s.roots, s.anchor))
}
pub(super) fn proof(root: &Value, records: &[Record], text: &str) -> Option<Value> {
    let mut p = act_dispatch::memory_proof(&[root], records, text)?;
    let v = root["version"].as_str()?;
    let record = records.iter().find(|r| r.digest == v)?;
    if !matches!(&record.body,Event::Episode{act,..}if matches!(act.as_str(),"project_plan"|"composite_goal"|"multi_goal_dispatch"|"goal_revision"|"goal_change"))
    {
        return None;
    }
    let mut t = Theory::new();
    let a = t.claim(&format!("admitted_version_{}", &v[..24])).ok()?;
    let q = t.claim("goal_version_available").ok()?;
    t.known(a).ok()?;
    t.rule(resolve::Rule::when([a]).then([q])).ok()?;
    let proof = t.resolve(
        &Query {
            why: vec![q],
            ..Query::default()
        },
        resolve::Limits::DEFAULT,
    );
    let value = proof.json(&t);
    if !proof.known_holds() || !proof.matches_theory(&t) || value["why"][0]["verdict"] != "follows"
    {
        return None;
    }
    p["version_record"] = json!(v);
    p["version_proof"] = value;
    Some(p)
}
pub(super) fn plan(text: &str, records: &[Record]) -> Option<act_dispatch::Plan> {
    let (name, op) = direct(text)?;
    let s = snapshot(records)?;
    // Legacy read receipts on an unchanged root stay with the original verifier.
    if matches!(op, Op::Read(false))
        && !s.changed
        && records.iter().any(|r| {
            r.digest == s.anchor && matches!(&r.body,Event::Episode {act,..} if act!="project_plan")
        })
    {
        return None;
    }
    if matches!(op, Op::Propose(_))
        && !s.changed
        && s.roots
            .iter()
            .all(|r| r["constraints"].as_array().is_some_and(|c| c.is_empty()))
    {
        return None;
    }
    let root = goal_reasoning::pick(name.as_deref(), &s.roots);
    let mut parts = Vec::new();
    let mut directives = Vec::new();
    let mut receipt = json!({"status":"ambiguous_scope"});
    let mut read = Value::Null;
    let mut act = "goal_revision_repair";
    if let Some(r) = root {
        let topic = r["topic"].as_str()?;
        read = proof(r, records, text)?;
        match &op {
            Op::Read(historical) => {
                let version = if *historical {
                    r["history"].as_array()?.last()
                } else {
                    Some(r)
                };
                act = "goal_revision_read";
                if let Some(v) = version {
                    let cs = v["constraints"].as_array()?;
                    if *historical {
                        let mut old = r.clone();
                        old["constraints"] = v["constraints"].clone();
                        old["version"] = v["version"].clone();
                        read = proof(&old, records, text)?;
                    }
                    parts.push(format!(
                        "Pour {topic}, {} : {}.",
                        if *historical {
                            "la version précédente retenait"
                        } else {
                            "les contraintes actuelles sont"
                        },
                        if cs.is_empty() {
                            "aucune contrainte explicite".into()
                        } else {
                            cs.iter()
                                .filter_map(description)
                                .collect::<Vec<_>>()
                                .join(" ; ")
                        }
                    ));
                    receipt =
                        json!({"status":"read_version","version":v["version"],"constraints":cs});
                } else {
                    parts.push(format!(
                        "Pour {topic}, aucune version antérieure n’est enregistrée."
                    ));
                    receipt = json!({"status":"no_history"});
                }
            }
            Op::Propose(p) => {
                act = "goal_revision_proposal";
                parts.push(format!("Je comprends cette hypothèse pour {topic} : « {text} ». Je conserve les contraintes actuelles tant que tu ne les modifies pas explicitement."));
                receipt = json!({"status":"proposal_only","proposal":p});
            }
            _ => {
                let m = mutate(&s.roots, name.as_deref(), &op)?;
                let mut added_digest = None;
                if let Some(c) = &m.added {
                    let d = spec_directive(c);
                    let rec = record(
                        next_seq(records)?,
                        records.last()?.digest.clone(),
                        Event::Directive {
                            directive: d.clone(),
                        },
                    )
                    .ok()?;
                    added_digest = Some(rec.digest.clone());
                    directives.push(d);
                }
                if matches!(m.status, "added" | "replaced" | "removed") {
                    act = "goal_revision";
                    let old = r["constraints"].as_array()?;
                    let removed = old
                        .iter()
                        .filter(|x| m.removed.iter().any(|d| x["digest"] == *d))
                        .filter_map(|x| x["source"].as_str())
                        .collect::<Vec<_>>()
                        .join(" ; ");
                    let next = m.added.as_ref().map(|x| x.source.as_str()).unwrap_or("");
                    parts.push(match m.status {
                        "added" if m.added.as_ref().is_some_and(|c| c.kind.starts_with("prefer_")) => format!("Pour {topic}, je retiens cette préférence sans en faire une obligation : « {next} »."),
                        "added" => format!("Pour {topic}, j’ajoute cette contrainte : {next}."),
                        "removed" => {
                            format!("Pour {topic}, je retire cette contrainte : {removed}.")
                        }
                        _ => format!("Pour {topic}, je remplace « {removed} » par « {next} »."),
                    });
                    parts.push("Je conserve l’ancienne version dans le rhizome ; cela ne déclenche aucune action extérieure.".into());
                } else if m.status == "already_present" {
                    parts.push(format!("Cette contrainte est déjà définie pour {topic}. Je garde la version existante."));
                } else {
                    let cs = r["constraints"].as_array()?;
                    let actual = cs
                        .iter()
                        .filter_map(|x| x["source"].as_str())
                        .collect::<Vec<_>>()
                        .join(" ; ");
                    parts.push(format!("Pour {topic}, je garde la version actuelle : {}. Précise la contrainte à remplacer ou retirer.",if actual.is_empty(){"aucune contrainte explicite".into()}else{actual}));
                }
                receipt = json!({"status":m.status,"removed":m.removed,"added_digest":added_digest,"added":m.added});
            }
        }
    } else {
        parts.push(format!("À quel objectif rattacher cette demande : {} ? Je ne modifie aucun des deux sans choix explicite.",s.roots.iter().filter_map(|v|v["topic"].as_str()).collect::<Vec<_>>().join(" ou ")));
    }
    let proof = json!({"schema":"goal-revision/1","goal_revision":{"status":receipt["status"],"operation":receipt,"root":root.map(|r|r["digest"].clone()),"base_version":root.map(|r|r["version"].clone()),"source":text,"byte_start":0,"byte_end":text.len(),"prefix":records.last()?.digest,"anchor":s.anchor,"actor":"local_interlocutor","read_proof":read,"authority":false,"effect":if act=="goal_revision"{"local_specification_only"}else{"read_only"},"execution":"none"}});
    Some(act_dispatch::goal_transition(act, parts, proof, directives))
}
pub(super) fn verify_episode(
    input: &str,
    output: &str,
    act: &str,
    focus: &Option<Prop>,
    before: &[Record],
) -> Result<()> {
    if focus.is_some() {
        return Err("goal revision became fact".into());
    }
    let mut j = before.len();
    while j > 0
        && matches!(&before[j-1].body,Event::Directive{directive}if directive.kind=="constraint")
    {
        j -= 1;
    }
    let (greeting, text) = discourse::greeting_prefix(input);
    let p = plan(text, &before[..j]).ok_or("goal revision cannot replay")?;
    if p.act != act || p.directives.len() != before.len() - j {
        return Err("goal revision effects diverge".into());
    }
    for (d, r) in p.directives.iter().zip(&before[j..]) {
        if !matches!(&r.body,Event::Directive{directive}if directive==d) {
            return Err("goal revision directive mismatch".into());
        }
    }
    let mut parts = p.parts;
    if let Some(g) = greeting {
        parts.insert(0, g);
    }
    if compose(act, parts)?["text"].as_str() != Some(output) {
        return Err("goal revision text mismatch".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn next(s: &mut Value, text: &str) -> Value {
        let r=turn(&json!({"op":"turn","text":text,"records":s["records"],"require_graph":true,"actual_graph":s["graph"],"allow_public_research":false})).unwrap();
        *s = r.clone();
        r
    }
    fn empty() -> Value {
        turn(&json!({"op":"inspect","records":[]})).unwrap()
    }
    #[test]
    fn archived_budget_explanation_reopens_with_exact_text() {
        let mut s = empty();
        let start = next(
            &mut s,
            "Je veux fabriquer un meuble, budget maximum 70 euros.",
        );
        let prefix: Vec<Record> = serde_json::from_value(start["records"].clone()).unwrap();
        // Frozen episode text from the original budget operator. Do not
        // construct the expected wording with the current renderer.
        for (input, answer) in [
            (
                "Et si budget 60 ?",
                "Pour un meuble, passer à 60 euros ferait 10 euros de moins par rapport à « budget maximum 70 euros ».",
            ),
            (
                "Et si budget 70 ?",
                "Pour un meuble, le montant envisagé serait identique à celui de départ (« budget maximum 70 euros »).",
            ),
        ] {
            let mut records = prefix.clone();
            append(
                &mut records,
                Event::Episode {
                    reading: None,
                    input: input.into(),
                    act: "goal_simulate".into(),
                    output: format!("{answer} Cette hypothèse laisse tes critères inchangés."),
                    focus: None,
                },
            )
            .unwrap();
            let mut bad = records.clone();
            let explanation = |text: &str| Event::Episode {
                reading: None,
                input: "Pourquoi ?".into(),
                act: "goal_continue".into(),
                output: format!(
                    "{text} Je compare une hypothèse aux critères retenus. Le coût réel reste à vérifier."
                ),
                focus: None,
            };
            append(&mut records, explanation(answer)).unwrap();
            let mut resumed = turn(&json!({"op":"inspect","records":records})).unwrap();
            assert_eq!(
                next(&mut resumed, "Quelles contraintes ?")["world"]["goal_revision"]["base_version"],
                start["turn_receipt"]["head"]
            );
            // Even a freshly hashed record cannot switch the base amount.
            append(
                &mut bad,
                explanation(&answer.replace("maximum 70", "maximum 90")),
            )
            .unwrap();
            assert!(turn(&json!({"op":"inspect","records":bad})).is_err());
        }
    }
    #[test]
    fn archived_nominal_simulation_cannot_explain_another_object() {
        let mut s = empty();
        let start = next(&mut s, "Je veux fabriquer un meuble, sans métal.");
        let mut records: Vec<Record> = serde_json::from_value(start["records"].clone()).unwrap();
        let answer =
            "Pour un meuble, « avec du métal » demanderait de revoir une contrainte existante.";
        append(
            &mut records,
            Event::Episode {
                reading: None,
                input: "Et avec du métal ?".into(),
                act: "goal_simulate".into(),
                focus: None,
                output: format!("{answer} Cette hypothèse laisse tes critères inchangés."),
            },
        )
        .unwrap();
        for (candidate, ok) in [
            (answer.to_owned(), true),
            (answer.replace("métal", "bois"), false),
        ] {
            let mut chain = records.clone();
            append(&mut chain,Event::Episode{
                reading:None,
                input:"Pourquoi ?".into(),act:"goal_continue".into(),focus:None,
                output:format!("{candidate} Je compare une hypothèse aux critères retenus. Le coût réel reste à vérifier.")
            }).unwrap();
            assert_eq!(turn(&json!({"op":"inspect","records":chain})).is_ok(), ok);
        }
    }
    #[test]
    fn exact_revision_replaces_cap_and_retains_prior_version() {
        let mut s = empty();
        next(
            &mut s,
            "Je veux fabriquer un tabouret, budget maximum 40 euros.",
        );
        let a = next(&mut s, "Finalement, budget maximum 32 euros.");
        assert_eq!(a["act"], "goal_revision", "{a}");
        assert_eq!(a["world"]["goal_revision"]["status"], "replaced");
        let old = a["records"].as_array().unwrap().clone();
        let b = next(&mut s, "Est-ce compatible avec 35 euros ?");
        assert_eq!(
            b["world"]["goal_spec_query"]["result"]["status"], "above_cap",
            "{b}"
        );
        let c = next(&mut s, "Quelles étaient les contraintes avant ?");
        assert_eq!(c["act"], "goal_revision_read", "{c}");
        assert!(c["text"].as_str().unwrap().contains("40 euros"));
        assert_eq!(&c["records"].as_array().unwrap()[..old.len()], &old);
        assert!(
            a["graph"]["edges"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["kind"] == "REMPLACE"
                    && e["from"]
                        == format!(
                            "r_{}",
                            &old.last().unwrap()["digest"].as_str().unwrap()[..24]
                        ))
        );
    }
    #[test]
    fn scoped_add_remove_and_proposal_no_mutation() {
        let mut s = empty();
        next(&mut s, "Je veux apprendre les marées.");
        let a = next(&mut s, "Avec des illustrations.");
        assert_eq!(a["world"]["goal_revision"]["status"], "added", "{a}");
        let r = next(&mut s, "Et si on supprimait les illustrations ?");
        assert_eq!(r["act"], "goal_revision_proposal", "{r}");
        let r = next(&mut s, "Quelles contraintes ?");
        assert!(r["text"].as_str().unwrap().contains("illustrations"));
        let r = next(&mut s, "Retire la contrainte sur les illustrations.");
        assert_eq!(r["world"]["goal_revision"]["status"], "removed", "{r}");
        let r = next(&mut s, "Quelles contraintes ?");
        assert!(
            r["text"]
                .as_str()
                .unwrap()
                .contains("aucune contrainte explicite")
        );
    }
    #[test]
    fn ambiguous_and_mixed_actions_never_commit() {
        let mut s = empty();
        next(
            &mut s,
            "Je veux construire un abri. Je veux apprendre les étoiles.",
        );
        let a = next(&mut s, "Budget maximum 20 euros.");
        assert_eq!(a["world"]["goal_revision"]["status"], "ambiguous_scope");
        let a = next(&mut s, "Pour le premier objectif, budget maximum 20 euros.");
        assert_eq!(a["world"]["goal_revision"]["status"], "added", "{a}");
        let old = a["records"].as_array().unwrap().len();
        let z = next(&mut s, "Sans bois ; ouvre la caméra.");
        assert!(z["avatar_request"].is_null());
        assert!(
            z["records"].as_array().unwrap()[old..]
                .iter()
                .all(|r| r["body"]["kind"] != "directive")
        );
    }
}
