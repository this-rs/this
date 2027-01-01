//! Candidate native graph-content protocol, built on existing UsageDesc.
//! Caller MUST verify current, authenticated persona scope/capsule and exact
//! Obrain readback identity before invoking. No IO, tools, grants or raw prose.
use super::*;
use this_descriptor::module::{ArgSource, ModuleDescriptor, UsageDesc};

#[derive(Clone, Debug)]
struct Typed {
    claims: BTreeMap<String, (Prop, bool)>,
    observations: BTreeMap<String, (String, String)>,
    rules: Vec<(String, String, Link)>,
    sources: BTreeMap<(String, String), Vec<String>>,
    targets: Vec<String>,
}
#[derive(Clone, Debug)]
struct Content {
    clauses: Vec<super::graph_render::Clause>,
    proofs: Vec<Value>,
    contradiction: bool,
    unsettled: bool,
    selection: Vec<Value>,
}
#[derive(Clone)]
enum Artifact {
    Readback(Value),
    Typed(Typed),
    Proof(Content),
    Text(Value),
}
enum Arg<'a> {
    Literal(Value),
    Previous(&'a Artifact),
}
fn prop_key(p: &Prop, t: bool) -> String {
    if t { p.id() } else { format!("n_{}", p.id()) }
}
fn read_typed(actual: &Value, m: &Memory, subject: &str) -> Result<Typed> {
    if subject.trim().is_empty() || subject.len() > 150 {
        return Err("sujet hors contrat".into());
    }
    let ns = actual["nodes"].as_array().ok_or("nœuds Obrain absents")?;
    let es = actual["edges"]
        .as_array()
        .ok_or("relations Obrain absentes")?;
    let mut nodes = BTreeMap::new();
    for n in ns {
        let k = n["cle"].as_str().ok_or("identifiant absent")?;
        if nodes.insert(k, n).is_some() {
            return Err("nœud dupliqué".into());
        }
    }
    let mut claims = BTreeMap::new();
    let mut observations = BTreeMap::new();
    let mut sources = BTreeMap::<(String, String), Vec<String>>::new();
    let mut add = |p: &Prop| -> Result<()> {
        for truth in [true, false] {
            let k = prop_key(p, truth);
            if nodes
                .get(k.as_str())
                .is_none_or(|n| n["label"] != "Claim" || n["valide"] != "oui")
            {
                return Err("identité de proposition absente du graphe relu".into());
            }
            claims.entry(k).or_insert((p.clone(), truth));
        }
        Ok(())
    };
    for (id, p, t) in &m.obs {
        add(p)?;
        let ev = format!("e_{}", &id[..24]);
        if nodes.get(ev.as_str()).is_none_or(|n| {
            n["label"] != "Evidence" || n["confiance"] != "observe" || n["valide"] != "oui"
        }) {
            return Err("preuve absente du graphe relu".into());
        }
        observations.insert(ev, (prop_key(p, *t), id.clone()));
    }
    for (id, a, at, b, bt) in &m.rules {
        add(a)?;
        add(b)?;
        sources
            .entry((prop_key(a, *at), prop_key(b, *bt)))
            .or_default()
            .push(id.clone());
    }
    let targets = claims
        .iter()
        .filter(|(_, (p, _))| normal(&p.subject) == normal(subject))
        .map(|(k, _)| k.clone())
        .collect::<Vec<_>>();
    let mut rules = vec![];
    let sem = |k: &str| claims.contains_key(k) || observations.contains_key(k);
    for e in es {
        let (a, b) = (
            e["from"].as_str().ok_or("source absente")?,
            e["to"].as_str().ok_or("destination absente")?,
        );
        if !sem(a) || !sem(b) {
            continue;
        }
        match e["kind"].as_str() {
            Some("REFUTE") => {
                if a != format!("n_{b}") && b != format!("n_{a}") {
                    return Err("contre-proposition incohérente".into());
                }
                rules.push((a.into(), b.into(), Link::Excludes));
            }
            Some("DEPEND_DE") => {
                if let Some((wanted, _)) = observations.get(a) {
                    if wanted != b {
                        return Err("liaison de preuve incohérente".into());
                    }
                } else if !sources.contains_key(&(a.into(), b.into())) {
                    return Err("règle sans provenance active".into());
                }
                rules.push((a.into(), b.into(), Link::Requires));
            }
            _ => {}
        }
    }
    Ok(Typed {
        claims,
        observations,
        rules,
        sources,
        targets,
    })
}
fn prove(t: &Typed, mode: &str) -> Result<Content> {
    if !["all", "derived"].contains(&mode) {
        return Err("mode de contenu absent du catalogue".into());
    }
    let mut reached = t.targets.iter().cloned().collect::<BTreeSet<_>>();
    let mut pending = t.targets.clone();
    while let Some(k) = pending.pop() {
        for (a, b, _) in &t.rules {
            let other = if a == &k {
                b
            } else if b == &k {
                a
            } else {
                continue;
            };
            if reached.insert(other.clone()) {
                pending.push(other.clone())
            }
        }
    }
    let mut theory = Theory::new();
    let mut map = BTreeMap::new();
    for n in &reached {
        let l = theory.claim(n)?;
        if t.observations.contains_key(n) {
            theory.known(l)?;
        }
        map.insert(n.clone(), l);
    }
    let mut rule_ids = BTreeSet::new();
    for (a, b, link) in &t.rules {
        if let (Some(x), Some(y)) = (map.get(a), map.get(b)) {
            match link {
                Link::Requires => {
                    theory.implies(*x, *y)?;
                    if let Some(s) = t.sources.get(&(a.clone(), b.clone())) {
                        rule_ids.extend(s.iter().cloned());
                    }
                }
                Link::Excludes => {
                    theory.excludes(*x, *y)?;
                }
                _ => return Err("lien sémantique hors domaine".into()),
            }
        }
    }
    let mut good = vec![];
    let mut contradiction = false;
    let mut unsettled = false;
    for k in &t.targets {
        let l = *map.get(k).ok_or("proposition absente")?;
        let a = theory.resolve(
            &Query {
                why: vec![l],
                consequences: false,
                ..Query::default()
            },
            resolve::Limits::DEFAULT,
        );
        let receipt = a.json(&theory);
        if !a.known_holds() {
            if receipt["status"] == "contradiction" {
                contradiction = true;
            } else {
                unsettled = true;
            }
            continue;
        }
        let why = &receipt["why"][0];
        if why["verdict"] != "follows" || why["proved"] != true || why["level"] != "certain" {
            continue;
        }
        let (p, truth) = &t.claims[k];
        let direct = t.observations.values().find(|(target, _)| target == k);
        if mode == "derived" && direct.is_some() {
            continue;
        }
        let mut from = why["from"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| {
                x["literal"]
                    .as_str()
                    .and_then(|literal| t.observations.get(literal).map(|(_, id)| id.clone()))
            })
            .collect::<BTreeSet<_>>();
        if let Some((_, id)) = direct {
            from.insert(id.clone());
        }
        if from.is_empty() {
            return Err("preuve sans observation déclarée".into());
        }
        good.push((k.clone(),super::graph_render::Clause{subject:p.subject.clone(),predicate:p.predicate.clone(),object:p.object.clone(),truth:*truth,derived:direct.is_none()},json!({"claim":k,"proved":receipt,"source_record_digests":from,"rules_in_reached_capsule":rule_ids})));
    }
    let mut out = Content {
        clauses: vec![],
        proofs: vec![],
        contradiction,
        unsettled,
        selection: vec![],
    };
    if contradiction || unsettled {
        return Ok(out);
    }
    // Native solver selects each next admitted content item. No candidate can add
    // a proposition unsupported by the actual proof above.
    while !good.is_empty() && out.clauses.len() < 12 {
        let mut options = good
            .iter()
            .map(|(k, p, _)| (k.as_str(), if p.derived { 10 } else { 20 }))
            .collect::<Vec<_>>();
        options.push(("stop", 0));
        let (name, receipt) = select_native(options)?;
        if name == "stop" {
            break;
        }
        let i = good
            .iter()
            .position(|(k, _, _)| k == &name)
            .ok_or("choix de contenu hors domaine")?;
        let (_, p, proof) = good.remove(i);
        out.clauses.push(p);
        out.proofs.push(proof);
        out.selection.push(receipt);
    }
    Ok(out)
}
fn arg<'a>(
    u: &UsageDesc,
    s: usize,
    key: &str,
    params: &Value,
    out: &'a [Artifact],
) -> Result<Arg<'a>> {
    let src = u.steps[s].args.get(key).ok_or("argument absent")?;
    match src {
        ArgSource::Literal { value } => Ok(Arg::Literal(value.clone())),
        ArgSource::Param { name } => Ok(Arg::Literal(
            params.get(name).ok_or("paramètre absent")?.clone(),
        )),
        ArgSource::Step { index, field } if field == "result" && *index < s => {
            Ok(Arg::Previous(out.get(*index).ok_or("étape non acquittée")?))
        }
        _ => Err("source d'argument invalide".into()),
    }
}
/// Host must supply already verified actual graph and memory; the method is
/// not directly exposed as unscoped network or user command.
pub(super) fn execute(
    usage: UsageDesc,
    params: &Value,
    m: &Memory,
    actual: &Value,
) -> Result<Value> {
    let mut descriptor = ModuleDescriptor::new("graph_text", "0.1.0");
    descriptor.usages.push(usage.clone());
    if !descriptor.check_usages().is_empty() {
        return Err("usage descriptif refusé".into());
    }
    let mut output = vec![];
    let mut steps = vec![];
    for (i, s) in usage.steps.iter().enumerate() {
        let a = match s.tool.as_str() {
            "read_verified" if s.args.is_empty() => Artifact::Readback(actual.clone()),
            "typed_subject" if s.args.len() == 2 => {
                let Arg::Previous(Artifact::Readback(g)) =
                    arg(&usage, i, "graph", params, &output)?
                else {
                    return Err("graphe relu exigé".into());
                };
                let Arg::Literal(v) = arg(&usage, i, "subject", params, &output)? else {
                    return Err("sujet typé exigé".into());
                };
                Artifact::Typed(read_typed(g, m, v.as_str().ok_or("sujet texte exigé")?)?)
            }
            "prove" if s.args.len() == 2 => {
                let Arg::Previous(Artifact::Typed(t)) = arg(&usage, i, "typed", params, &output)?
                else {
                    return Err("propositions typées exigées".into());
                };
                let Arg::Literal(v) = arg(&usage, i, "mode", params, &output)? else {
                    return Err("mode texte exigé".into());
                };
                Artifact::Proof(prove(t, v.as_str().ok_or("mode texte exigé")?)?)
            }
            "render" if s.args.len() == 1 => {
                let Arg::Previous(Artifact::Proof(p)) = arg(&usage, i, "proof", params, &output)?
                else {
                    return Err("plan prouvé exigé".into());
                };
                let text = super::graph_render::render(p.clauses.clone(), p.contradiction)
                    .map_err(str::to_string)?;
                Artifact::Text(
                    json!({"text":text,"content_plan":p.clauses.iter().map(|c|json!({"subject":c.subject,"predicate":c.predicate,"object":c.object,"truth":c.truth,"derived":c.derived})).collect::<Vec<_>>(),"proofs":p.proofs,"selection":p.selection,"contradiction":p.contradiction,"unsettled":p.unsettled,"scope":"propositions et règles déclarées uniquement"}),
                )
            }
            _ => return Err("opération non accordée au protocole local".into()),
        };
        output.push(a);
        steps.push(s.tool.clone());
    }
    let Some(Artifact::Text(mut r)) = output.pop() else {
        return Err("usage incomplet : aucune réalisation".into());
    };
    r["protocol"] = json!({"usage":usage,"steps":steps,"external_effect":false});
    Ok(r)
}

/// Reuse the same discourse-operation grammar after resolving an explicit
/// subject by token boundaries against active, typed graph claims. We do not
/// assign a response to a whole prompt, nor select a homonymous/partial subject.
pub(super) fn subject_operation(n: &str, m: &Memory) -> Option<(String, &'static str)> {
    let words = n.split_whitespace().collect::<Vec<_>>();
    let mut subjects = BTreeMap::new();
    for p in m
        .obs
        .iter()
        .map(|(_, p, _)| p)
        .chain(m.rules.iter().flat_map(|(_, a, _, b, _)| [a, b]))
    {
        let key = normal(&p.subject);
        if key.is_empty()
            || matches!(
                key.as_str(),
                "toi" | "moi" | "je" | "tu" | "il" | "elle" | "ca"
            )
        {
            continue;
        }
        subjects.insert(key, p.subject.clone());
    }
    let mut matches = Vec::new();
    for (key, subject) in subjects {
        let full = key.split_whitespace().collect::<Vec<_>>();
        // Morphological normalization of the determiner only. A contraction
        // ("du", "des") may replace the article while the noun phrase stays
        // unchanged. The residual still must parse as a dialogue operation;
        // multiple candidates remain ambiguous.
        let bare =
            if full.len() > 1 && ["le", "la", "les", "l", "un", "une", "des"].contains(&full[0]) {
                &full[1..]
            } else {
                full.as_slice()
            };
        let locate = |tokens: &[&str]| {
            words
                .windows(tokens.len())
                .enumerate()
                .filter(|(_, s)| *s == tokens)
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        };
        let mut tokens = full.as_slice();
        let mut starts = locate(tokens);
        if starts.is_empty() && bare != tokens {
            tokens = bare;
            starts = locate(tokens);
        }
        if starts.len() != 1 {
            continue;
        }
        let i = starts[0];
        let residual = words[..i]
            .iter()
            .chain(words[i + tokens.len()..].iter())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(op) = context_core::parse(&residual) {
            matches.push((
                subject,
                if op == context_core::Operation::Consequence {
                    "derived"
                } else {
                    "all"
                },
            ));
        }
    }
    if matches.len() == 1 {
        matches.pop()
    } else {
        None
    }
}
pub(super) fn description_usage(mode: &str) -> Result<UsageDesc> {
    serde_json::from_value(json!({"name":"description","params":["subject"],"steps":[
     {"tool":"read_verified","args":{}},
     {"tool":"typed_subject","args":{"graph":{"from":"step","index":0,"field":"result"},"subject":{"from":"param","name":"subject"}}},
     {"tool":"prove","args":{"typed":{"from":"step","index":1,"field":"result"},"mode":{"from":"literal","value":mode}}},
     {"tool":"render","args":{"proof":{"from":"step","index":2,"field":"result"}}}]})).map_err(|e|e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn usage(mode: &str) -> UsageDesc {
        description_usage(mode).unwrap()
    }
    fn add(r: &mut Value, t: &str) {
        let v = turn(&json!({"text":t,"records":r})).unwrap();
        *r = v["records"].clone();
    }
    fn run(r: &Value, q: &str, mode: &str) -> Value {
        let rr: Vec<Record> = serde_json::from_value(r.clone()).unwrap();
        verify(&rr).unwrap();
        let m = Memory::replay(&rr);
        let g = Rhizome::from_memory(&m, None).plan(&rr); // unit fixture only, genuine Obrain readback in external witness
        execute(usage(mode), &json!({"subject":q}), &m, &g).unwrap()
    }
    #[test]
    fn data_driven_typed_content_and_revision() {
        for (sub, p, a, b) in [
            ("Lunéor", "rouge", "flotter", "traverser le lac"),
            ("Véluna", "fragile", "plier", "passer sous une arche"),
            ("Néria", "bleue", "nager", "traverser la rivière"),
            ("Icarel", "souple", "pivoter", "passer sur le pont"),
        ] {
            let mut r = json!([]);
            add(&mut r, &format!("{sub} est {p}."));
            add(&mut r, &format!("Si {sub} est {p} alors {sub} peut {a}."));
            add(&mut r, &format!("Si {sub} peut {a} alors {sub} peut {b}."));
            let text = run(&r, sub, "all");
            assert!(text["text"].as_str().unwrap().contains(b));
            assert_eq!(text["proofs"].as_array().unwrap().len(), 3);
            let derived = run(&r, sub, "derived");
            assert_eq!(derived["proofs"].as_array().unwrap().len(), 2);
            add(&mut r, &format!("Non, {sub} est solide."));
            let revised = run(&r, sub, "all");
            assert!(!revised["text"].as_str().unwrap().contains(b));
            assert!(revised["text"].as_str().unwrap().contains("solide"));
        }
    }
    #[test]
    fn actual_turn_uses_known_subject_graph() {
        let mut r = json!([]);
        for (sub, p, a, b) in [
            ("Lunéor", "rouge", "flotter", "traverser le lac"),
            ("Véluna", "fragile", "plier", "passer sous une arche"),
            ("Néria", "bleue", "nager", "traverser la rivière"),
            ("Icarel", "souple", "pivoter", "passer sur le pont"),
        ] {
            add(&mut r, &format!("{sub} est {p}."));
            add(&mut r, &format!("Si {sub} est {p} alors {sub} peut {a}."));
            add(&mut r, &format!("Si {sub} peut {a} alors {sub} peut {b}."));
            for prompt in [
                format!("Parle-moi de {sub}"),
                format!("Que sais-tu sur {sub} ?"),
                format!("Quelles sont les conséquences pour {sub} ?"),
            ] {
                let rr: Vec<Record> = serde_json::from_value(r.clone()).unwrap();
                let m = Memory::replay(&rr);
                let g = Rhizome::from_memory(&m, None).plan(&rr); // unit fixture: actual Obrain integration external
                let response =
                    turn(&json!({"text":prompt,"records":r,"require_graph":true,"actual_graph":g}))
                        .unwrap();
                assert_eq!(response["act"], "graph_text", "{prompt}: {response}");
                assert!(
                    response["text"].as_str().unwrap().contains(b),
                    "{prompt}: {response}"
                );
                assert!(response["tool_request"].is_null());
                assert!(response["world"]["proofs"].as_array().unwrap().len() >= 2);
            }
        }
        let rr: Vec<Record> = serde_json::from_value(r.clone()).unwrap();
        let m = Memory::replay(&rr);
        let g = Rhizome::from_memory(&m, None).plan(&rr);
        let denied = turn(
            &json!({"text":"Parle-moi de Lunéor","records":r,"require_graph":true,"actual_graph":{"nodes":[],"edges":[]}}),
        );
        assert!(denied.is_err());
        let response=turn(&json!({"text":"Parle-moi de Lunéor et Véluna","records":r,"require_graph":true,"actual_graph":g})).unwrap();
        assert_ne!(response["act"], "graph_text");
    }
    #[test]
    fn grants_and_invalid_refs() {
        let m = Memory::default();
        let g = Rhizome::from_memory(&m, None).plan(&[]);
        let mut u = usage("all");
        u.steps[0].tool = "external_ungranted".into();
        assert!(execute(u, &json!({"subject":"X"}), &m, &g).is_err());
        let mut u = usage("all");
        u.steps[1].args.insert(
            "graph".into(),
            ArgSource::Step {
                index: 2,
                field: "result".into(),
            },
        );
        assert!(execute(u, &json!({"subject":"X"}), &m, &g).is_err());
    }
}
