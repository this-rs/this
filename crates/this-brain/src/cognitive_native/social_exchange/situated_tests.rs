use super::*;

fn start() -> Value {
    turn(&json!({"op":"inspect","records":[]})).unwrap()
}

fn step(state: &mut Value, text: &str) -> Value {
    let v=turn(&json!({"op":"turn","records":state["records"],"require_graph":true,
        "actual_graph":state["graph"],"input_mode":"text","text":text,"allow_public_research":true})).unwrap();
    eprintln!("{text} -> {} {}", v["act"], v["text"]);
    assert!(
        v["tool_request"].is_null() && v["avatar_request"].is_null(),
        "{text}"
    );
    let effects = v["turn_receipt"]["effects"].as_array().unwrap();
    assert_eq!(effects.len(), 1, "{text}: {effects:?}");
    assert_eq!(effects[0]["kind"], "episode");
    *state = v.clone();
    v
}

fn graph(v: &Value) -> &Value {
    let g = &v["world"]["social_exchange"];
    assert_eq!(
        g["proof"]["known_holds"], true,
        "{} {}",
        v["act"], v["text"]
    );
    assert_eq!(g["strategy"]["proved"], true);
    assert_eq!(g["authority"], false);
    assert_eq!(g["fact_mutation"], false);
    g
}

#[test]
fn question_evidence_replies_and_disengagement() {
    let mut s = start();
    let first = step(&mut s, "Ce matin j’ai passé un entretien pour un stage.");
    assert_eq!(graph(&first)["nodes"][0]["kind"], "reported_event");
    assert!(first["text"].as_str().unwrap().ends_with('?'));
    let detail = step(&mut s, "Surtout les questions techniques.");
    assert_eq!(
        graph(&detail)["nodes"][0]["depends_on"][0]["episode"],
        first["turn_receipt"]["head"]
    );
    let recall = step(&mut s, "De quoi je viens de te parler ?");
    assert!(
        recall["text"]
            .as_str()
            .unwrap()
            .contains("questions techniques")
    );
    assert_eq!(
        graph(&recall)["prior_episode"],
        detail["turn_receipt"]["head"]
    );
    let last = step(&mut s, "Merci, je dois y aller.");
    assert!(!last["text"].as_str().unwrap().contains('?'));
    let records = serde_json::from_value::<Vec<Record>>(last["records"].clone()).unwrap();
    assert!(situated("Le temps de réponse.", &records).is_none());
    assert!(situated("Tu en penses quoi ?", &records).is_none());
}

#[test]
fn attributed_story_never_claims_an_outcome() {
    let mut s = start();
    let a = step(&mut s, "J’ai peur de rater mon oral demain.");
    assert_eq!(graph(&a)["nodes"][0]["kind"], "expressed_worry");
    let b = step(&mut s, "Et toi, ça t’est déjà arrivé ?");
    assert!(
        b["text"]
            .as_str()
            .unwrap()
            .contains("expérience personnelle")
    );
    let c = step(&mut s, "Qu’est-ce qui m’inquiète ?");
    assert!(
        c["text"]
            .as_str()
            .unwrap()
            .contains("peur de rater mon oral")
    );
    assert_eq!(c["self"]["observations"], 0);
    let d = step(&mut s, "Je veux juste vider mon sac.");
    assert!(!d["text"].as_str().unwrap().contains('?'));
    let e = step(&mut s, "Je me suis disputée avec mon frère.");
    assert!(!e["text"].as_str().unwrap().contains('?'));
    assert_eq!(
        graph(&e)["strategy"]["listening"],
        d["turn_receipt"]["head"]
    );
}

#[test]
fn reversible_style_is_episodic_and_replayed() {
    let mut s = start();
    let first = step(&mut s, "On se dit vous ?");
    assert_eq!(graph(&first)["strategy"]["formal"], true);
    step(&mut s, "Sans me poser de questions.");
    let a = step(&mut s, "Je viens de gagner un concours de dessin.");
    assert!(!a["text"].as_str().unwrap().contains('?'));
    assert!(a["text"].as_str().unwrap().contains("vous"));
    step(&mut s, "Arrête de me vouvoyer.");
    let b = step(&mut s, "Tu peux me poser des questions.");
    assert_eq!(graph(&b)["strategy"]["formal"], false);
    assert!(b["text"].as_str().unwrap().contains('?'));
    let r: Vec<Record> = serde_json::from_value(s["records"].clone()).unwrap();
    verify(&r).unwrap();
    assert!(!formal(&r));
    assert!(!context::Style::read(&r).no_questions);
}

#[test]
fn no_unsupported_residual_or_invented_answer() {
    for source in [
        "Le stress du voyage.",
        "Parce que j’ai mal dormi.",
        "Tu en penses quoi ?",
        "J’ai posé les clés sous le tapis.",
        "J’ai perdu mon portefeuille dans le train.",
        "J’ai raté le bus et ouvre la caméra.",
        "J’ai une présentation à 14h.",
        "Il dit que j’ai peur.",
        "« J’ai envie de bavarder »",
        "Je veux fabriquer une table.",
        "J’ai gagné un prix, tu peux appeler mon père ?",
    ] {
        assert!(situated(source, &[]).is_none(), "{source}");
    }
}

#[test]
fn explicit_uncertainty_and_reasons_have_distinct_sources() {
    for s in [
        "Je suis inquiet pour mon examen.",
        "Je suis triste parce que j’ai raté le train.",
        "Je suis stressée à cause de mon stage.",
    ] {
        let p = situated(s, &[])
            .or_else(|| plan(s, &[]))
            .unwrap_or_else(|| panic!("{s}"));
        let nodes = p.proof["social_exchange"]["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 2, "{s}");
        assert!(
            nodes[1]["depends_on"][0]["span"] == 0
                || nodes[1]["depends_on"][0] == "current_user_status_span"
        );
        for n in nodes {
            let from = n["byte_start"].as_u64().unwrap() as usize;
            let to = n["byte_end"].as_u64().unwrap() as usize;
            assert_eq!(n["source"], &s[from..to]);
        }
    }
    let mut s = start();
    let a = step(&mut s, "J’hésite à changer de travail.");
    assert_eq!(graph(&a)["nodes"][0]["kind"], "stated_uncertainty");
    let b = step(&mut s, "Je ne sais pas trop.");
    assert!(!b["text"].as_str().unwrap().contains('?'));
}

#[test]
fn two_possible_antecedents_need_a_real_choice() {
    let mut s = start();
    step(&mut s, "J’ai raté le train et j’ai gagné un concours.");
    let question = step(&mut s, "Tu en penses quoi ?");
    assert_eq!(question["act"], "social_repair");
    assert!(question["world"]["social_exchange"]["reference"]["selected"].is_null());
    let reply = step(&mut s, "Le deuxième.");
    let proof = &graph(&reply)["reference"];
    assert_eq!(proof["selected"], 1);
    assert_eq!(proof["answer_to"], question["turn_receipt"]["head"]);
    let answer = reply["text"].as_str().unwrap();
    assert!(answer.contains("concours") && !answer.contains("train"));
}
