//! Answer questions about the actual native rhizome projection. The semantic
//! route is a bounded compositional grammar; evidence is derived from the graph,
//! not from a fixed prose answer or an external language model.
use super::*;

pub fn inquiry(n: &str) -> bool {
    let ts: Vec<_> = n.split_whitespace().collect();
    if ts.is_empty() || ts.len() > 40 {
        return false;
    }
    let owned = ts
        .iter()
        .any(|w| matches!(*w, "ton" | "ta" | "tes" | "toi"));
    let subject = ts.contains(&"rhizome") || ts.contains(&"graphe") || ts.contains(&"memoire");
    let method = matches!(
        ts[0],
        "qu" | "que"
            | "quel"
            | "quels"
            | "quelle"
            | "quelles"
            | "comment"
            | "pourquoi"
            | "combien"
            | "explique"
            | "decris"
            | "parle"
            | "montre"
            | "raconte"
            | "presente"
            | "c"
            | "est"
    );
    let mutative = ts.iter().any(|w| {
        matches!(
            *w,
            "efface"
                | "supprime"
                | "modifier"
                | "modifie"
                | "vide"
                | "reinitialise"
                | "detruis"
                | "reset"
        )
    });
    owned && subject && method && !mutative
}
fn count(map: &BTreeMap<String, usize>, key: &str) -> usize {
    map.get(key).copied().unwrap_or_default()
}
fn histogram(items: &[Value], field: &str) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for n in items {
        if let Some(v) = n[field].as_str() {
            *out.entry(v.into()).or_default() += 1
        }
    }
    out
}
fn shorten(s: &str, n: usize) -> String {
    let mut t = s.chars().take(n).collect::<String>();
    if s.chars().count() > n {
        t.push('…');
    }
    t
}
pub fn answer(
    m: &Memory,
    r: &[Record],
    graph_checked: bool,
    n: &str,
) -> Result<(Vec<String>, Value)> {
    // Same projection returned by op=inspect and checked against the host graph
    // when require_graph is true. Do not count the episode currently being answered.
    let graph = Rhizome::from_memory(m, None).plan(r);
    let nodes = graph["nodes"].as_array().ok_or("projection sans nœuds")?;
    let links = graph["edges"].as_array().ok_or("projection sans liens")?;
    let labels = histogram(nodes, "label");
    let relations = histogram(links, "kind");
    let status = histogram(nodes, "valide");
    let kinds = nodes
        .iter()
        .filter(|x| x["label"] == "Outil" && x["contract"].is_object())
        .collect::<Vec<_>>();
    let mut tools = Vec::new();
    for t in kinds {
        // Registration is evidence of a declared contract, never availability or success.
        tools.push(json!({"node":t["cle"],"name":t["texte"],"contract":t["contract"],"usage":t.get("usage").cloned().unwrap_or(Value::Null)}));
    }
    let examples = r
        .iter()
        .filter(|x| matches!(x.body, Event::SkillExample { .. }))
        .count();
    let learned = nodes
        .iter()
        .filter(|x| x["program"].is_string() && x["receipt"].is_object())
        .count();
    let observation_count = m.obs.len();
    let rules = m.rules.len();
    let evidence = count(&labels, "Evidence");
    let claims = count(&labels, "Claim");
    let n_retracted = count(&status, "non");
    let episodes = count(&labels, "Episode");
    let pending = m.pending.len();
    let unique_sources = m.sources.len();
    let questions = m.questions.len();
    let mut parts=vec![
  "Mon rhizome, c’est le graphe qui organise ce que je conserve et ce que je peux relier : observations, propositions, règles, questions, expériences et outils. Je reconstruis ses relations à partir du journal de nos échanges.".into(),
  format!("J’y compte, avant cette réponse, {} nœuds, {} liens et {} événements enregistrés. {} échanges, {} observations déclarées actives et {} règles actives. {} question(s) ouverte(s), {} source(s) distincte(s), {} compétence(s) de calcul identifiée(s).",nodes.len(),links.len(),r.len(),episodes,observation_count,rules,questions,unique_sources,learned)
 ];
    let words: Vec<_> = n.split_whitespace().collect();
    let tools_requested = words
        .iter()
        .any(|w| matches!(*w, "outil" | "outils" | "recherche"));
    let memory_requested = words
        .iter()
        .any(|w| matches!(*w, "memoire" | "souvenirs" | "appris"));
    let tool_names = tools
        .iter()
        .filter_map(|x| x["name"].as_str())
        .collect::<Vec<_>>()
        .join(" ; ");
    if tools_requested || (!memory_requested && !tools.is_empty()) {
        parts.push(format!("J’y trouve {} contrat(s) d’outil déclaré(s) : {}. Ce sont des capacités décrites, pas une garantie qu’un service soit accessible à cet instant.",tools.len(),tool_names));
        if let Some(t) = tools.iter().find(|t| t["node"] == "tool_public_search") {
            let u = &t["usage"];
            let requests = u["requests"].as_u64().unwrap_or_default();
            let useful = u["useful"].as_u64().unwrap_or_default();
            let empty = u["empty"].as_u64().unwrap_or_default();
            let failures = u["failures"].as_u64().unwrap_or_default();
            parts.push(format!("Pour la recherche publique, le journal contient {requests} demande(s), {useful} résultat(s) non vide(s), {empty} résultat(s) vide(s), {failures} échec(s) et {pending} demande(s) encore en attente. Un résultat non vide n’est pas à lui seul une preuve de vérité."));
        }
    }
    if let Some((_, p, t)) = m.obs.last() {
        parts.push(format!("Par exemple, la dernière observation déclarée encore active est « {} ». Je peux l’utiliser pour une déduction, mais elle reste une déclaration, pas une vérification indépendante.",shorten(&p.phrase(*t),130)));
    } else if let Some(q) = m.questions.last() {
        parts.push(format!(
            "Par exemple, une question conservée est « {} ». Elle reste à résoudre.",
            shorten(q, 130)
        ));
    } else {
        parts.push("Nous n’avons pas encore d’observation déclarée active à relier dans ce journal. Je ne vais pas en inventer pour remplir le graphe.".into());
    }
    let dependency = count(&relations, "DEPEND_DE");
    let support = count(&relations, "SOUTIENT");
    let refutation = count(&relations, "REFUTE");
    parts.push(format!("Ce graphe contient {} lien(s) de dépendance, {} lien(s) de soutien et {} lien(s) de réfutation. Je distingue les {} nœuds de type Evidence des {} propositions de type Claim ; {} nœud(s) invalidé(s) par des révisions restent traçables sans servir de faits actifs. Ces catégories ne garantissent pas la vérité indépendante des contenus.",dependency,support,refutation,evidence,claims,n_retracted));
    parts.push("Ce graphe n’est pas toute la connaissance possible : mes compétences apprises restent limitées, et ce journal ne démontre ni perception sémantique complète, ni conscience, ni accès à tout l’historique ChatGPT.".into());
    let proof = json!({
     "scope":"snapshot du rhizome natif reconstruit avant cet épisode ; métadonnées et déclarations, pas vérité externe",
     "snapshot_revision":graph["revision"],"snapshot_digest":graph["digest"],
     "host_graph_verified":graph_checked,
     "nodes":nodes.len(),"edges":links.len(),"events":r.len(),
     "labels":labels,"link_kinds":relations,"node_validity":status,
     "active_observations":observation_count,"active_rules":rules,"questions":questions,
     "unique_sources":unique_sources,"learned_example_count":examples,"learned_skill_count":learned,
     "registered_tools":tools,"pending_public_search":pending,
     "example_observation_record":m.obs.last().map(|(id,_,_)|id),
     "external_action":false
    });
    Ok((parts, proof))
}

#[cfg(feature = "monitor")]
pub(super) fn measurement(evidence: Value, records: &Value, graph: &Value) -> Result<Value> {
    let mut result =
        turn(&json!({"op":"inspect","require_graph":true,"records":records,"actual_graph":graph}))?;
    let row = &evidence["row"];
    let status = match row["status"].as_str() {
        Some("Measured") => "mesuré",
        Some("Estimated") => "estimé",
        Some("Invalidated") => "invalidé",
        Some("Refused") => "refusé",
        _ => "inconnu",
    };
    let mut parts = vec![format!("Le reçu {} est {status}.", row["receipt"])];
    if matches!(row["status"].as_str(), Some("Measured" | "Estimated")) {
        parts.push(format!(
            "La lecture vaut {} avec une incertitude de {} en codes de l’instrument.",
            row["value"], row["uncertainty"]
        ));
    }
    parts.push(
        match row["decision"].as_str() {
            Some("Pass") => "Le contrôle est conforme à son objectif local.",
            Some("Reject") => "Le contrôle sort des limites fixées.",
            _ => "Aucune conformité établie pour ce contrôle.",
        }
        .into(),
    );
    let answer = compose("inspect_measurement", parts)?;
    result["act"] = json!("inspect_measurement");
    result["text"] = answer["text"].clone();
    result["formulation"] = answer;
    result["world"] = evidence;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn next(r: &mut Value, t: &str) -> Value {
        let a = turn(&json!({"text":t,"records":r})).unwrap();
        *r = a["records"].clone();
        a
    }
    fn inspect(r: &Value) -> Value {
        turn(&json!({"op":"inspect","records":r})).unwrap()["graph"].clone()
    }
    fn assert_snapshot(a: &Value, b: &Value) {
        assert_eq!(a["act"], "rhizome_introspection");
        assert_eq!(a["world"]["snapshot_revision"], b["revision"]);
        assert_eq!(a["world"]["snapshot_digest"], b["digest"]);
        assert_eq!(
            a["world"]["nodes"].as_u64().unwrap() as usize,
            b["nodes"].as_array().unwrap().len()
        );
        assert_eq!(
            a["world"]["edges"].as_u64().unwrap() as usize,
            b["edges"].as_array().unwrap().len()
        );
        assert_eq!(a["decision"]["selected"], "rhizome_introspection");
        assert!(
            a["decision"]["scales"]
                .as_array()
                .unwrap()
                .iter()
                .all(|s| s["parts"] == s["proved"] && s["worth"] == s["most"])
        );
        assert!(a["tool_request"].is_null());
        assert_eq!(a["world"]["external_action"], false);
    }
    #[test]
    fn paraphrases_empty_journal_no_invented_knowledge() {
        for t in [
            "Qu'est ce que ton rhizome ?",
            "Parle moi de ton rhizome",
            "Comment est organisé ton rhizome ?",
            "Décris ton graphe de connaissances",
            "Que contient ta mémoire ?",
            "Explique-moi ton rhizome",
            "Montre-moi ton rhizome",
            "C'est quoi ton rhizome ?",
        ] {
            let mut r = json!([]);
            let before = inspect(&r);
            let a = next(&mut r, t);
            assert_snapshot(&a, &before);
            assert_eq!(a["world"]["active_observations"], 0);
            assert_eq!(a["world"]["events"], 0);
            assert_eq!(a["world"]["registered_tools"].as_array().unwrap().len(), 3);
            assert!(
                a["text"]
                    .as_str()
                    .unwrap()
                    .contains("0 observations déclarées actives")
            );
            if !normal(t).contains("memoire") {
                assert!(
                    a["text"].as_str().unwrap().contains("pas une garantie"),
                    "{t}: {}",
                    a["text"]
                );
            }
            assert!(
                a["text"]
                    .as_str()
                    .unwrap()
                    .contains("ne vais pas en inventer")
            );
            assert_eq!(r.as_array().unwrap().len(), 1);
            assert_eq!(r[0]["body"]["kind"], "episode");
        }
    }
    #[test]
    fn real_graph_counts_change_and_revisions_retained() {
        let mut r = json!([]);
        let root = inspect(&r);
        next(&mut r, "Le vélo est rouge.");
        next(
            &mut r,
            "Si le vélo est rouge alors le vélo peut participer.",
        );
        next(&mut r, "Non, le vélo est bleu.");
        let prior = inspect(&r);
        assert!(prior["nodes"].as_array().unwrap().len() > root["nodes"].as_array().unwrap().len());
        let a = next(&mut r, "Parle moi de ton rhizome");
        assert_snapshot(&a, &prior);
        assert_eq!(a["world"]["active_observations"], 1);
        assert_eq!(a["world"]["active_rules"], 1);
        assert_eq!(a["world"]["node_validity"]["non"], 1);
        assert!(a["text"].as_str().unwrap().contains("bleu"));
        assert!(
            a["text"]
                .as_str()
                .unwrap()
                .contains("déclaration, pas une vérification indépendante")
        );
        let prior = inspect(&r);
        let b = next(&mut r, "Qu'est ce que ton rhizome ?");
        assert_snapshot(&b, &prior);
        assert_eq!(
            b["world"]["events"].as_u64().unwrap(),
            a["world"]["events"].as_u64().unwrap() + 1
        );
        assert_eq!(
            b["world"]["active_observations"],
            a["world"]["active_observations"]
        );
    }
    #[test]
    fn actual_tool_history_results_failures_and_pending() {
        let mut r = json!([]);
        let q = next(&mut r, "Recherche sur internet la photosynthèse.");
        r=turn(&json!({"op":"tool_failure","request_id":q["tool_request"]["id"],"reason":"network","records":r})).unwrap()["records"].clone();
        let q = next(&mut r, "Relance la recherche");
        r=turn(&json!({"op":"tool_result","request_id":q["tool_request"]["id"],"sources":[{"title":"Témoin","url":"https://fr.wikipedia.org/wiki/Témoin","page_id":1,"excerpt":"Texte témoin."}],"records":r,"received_at":"test"})).unwrap()["records"].clone();
        next(&mut r, "Recherche sur internet Mars.");
        let prior = inspect(&r);
        let a = next(&mut r, "Quels outils contient ton rhizome ?");
        assert_snapshot(&a, &prior);
        let u = &a["world"]["registered_tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["node"] == "tool_public_search")
            .unwrap()["usage"];
        assert_eq!(u["requests"], 3);
        assert_eq!(u["useful"], 1);
        assert_eq!(u["failures"], 1);
        assert_eq!(a["world"]["pending_public_search"], 1);
        assert_eq!(a["world"]["unique_sources"], 1);
        assert!(a["text"].as_str().unwrap().contains("3 demande(s)"));
    }
    #[test]
    fn old_journal_host_graph_and_integrity() {
        let mut r = vec![];
        append(
            &mut r,
            Event::Episode {
                rendering: None,
                reading: None,
                input: "Bonjour".into(),
                act: "greeting".into(),
                output: "Salut !".into(),
                focus: None,
            },
        )
        .unwrap();
        append(
            &mut r,
            Event::Observation {
                prop: Prop {
                    subject: "Le vase".into(),
                    predicate: "est".into(),
                    object: "rouge".into(),
                },
                truth: true,
                source: "déclaration du témoin".into(),
            },
        )
        .unwrap();
        let r = json!(r);
        let graph = inspect(&r);
        let a=turn(&json!({"text":"Qu'est ce que ton rhizome ?","records":r,"require_graph":true,"actual_graph":graph})).unwrap();
        assert_snapshot(&a, &graph);
        assert_eq!(a["world"]["host_graph_verified"], true);
        assert_eq!(a["records"][0], r[0]);
        assert_eq!(a["records"][1], r[1]);
        let mut bad = graph.clone();
        bad["nodes"].as_array_mut().unwrap().pop();
        assert!(turn(&json!({"text":"Parle moi de ton rhizome","records":r,"require_graph":true,"actual_graph":bad})).is_err());
        let mut bad = r.clone();
        bad[0]["body"]["input"] = json!("altéré");
        assert!(turn(&json!({"text":"Parle moi de ton rhizome","records":bad})).is_err());
    }
    #[test]
    fn learned_skill_count_from_actual_receipt() {
        let mut r = json!([]);
        next(
            &mut r,
            "Apprends : Lina possède 7 jetons et reçoit 4 jetons. Combien de jetons a-t-elle ? => 11",
        );
        let a = next(&mut r, "Parle moi de ton rhizome");
        assert_eq!(a["world"]["learned_example_count"], 1);
        assert_eq!(a["world"]["learned_skill_count"], 0);
        next(
            &mut r,
            "Apprends : Lina possède 12 jetons et reçoit 3 jetons. Combien de jetons a-t-elle ? => 15",
        );
        let before = inspect(&r);
        let a = next(&mut r, "Parle moi de ton rhizome");
        assert_snapshot(&a, &before);
        assert_eq!(a["world"]["learned_example_count"], 2);
        assert_eq!(a["world"]["learned_skill_count"], 1);
    }
    #[test]
    fn unrelated_or_mutating_questions_not_routed() {
        assert!(!inquiry("qu est ce qu un rhizome vegetal"));
        assert!(!inquiry("efface ton rhizome"));
        assert!(!inquiry("parle moi de ton jardin"));
        let mut r = json!([]);
        assert_ne!(
            next(&mut r, "Combien font 2 + 3 ?")["act"],
            "rhizome_introspection"
        );
        let a = turn(
            &json!({"text":"Parle moi de ton rhizome","records":r,"allow_public_research":true}),
        )
        .unwrap();
        assert_eq!(a["act"], "rhizome_introspection");
        assert!(a["tool_request"].is_null());
    }
}
