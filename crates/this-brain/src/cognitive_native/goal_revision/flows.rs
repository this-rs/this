use super::*;
fn start() -> Value {
    turn(&json!({"op":"inspect","records":[]})).unwrap()
}
fn say(s: &mut Value, text: &str) -> Value {
    let response=turn(&json!({"op":"turn","records":s["records"],"require_graph":true,"actual_graph":s["graph"],"allow_public_research":false,"text":text})).unwrap_or_else(|e|panic!("{text} : {e}"));
    eprintln!("{text}: {} {}", response["act"], response["text"]);
    assert!(response["tool_request"].is_null() && response["avatar_request"].is_null());
    *s = response.clone();
    response
}
fn read(s: &mut Value, text: &str) -> Value {
    let len = s["records"].as_array().unwrap().len();
    let r = say(s, text);
    let added = &r["records"].as_array().unwrap()[len..];
    assert_eq!(added.len(), 1, "{text}");
    assert_eq!(added[0]["body"]["kind"], "episode");
    r
}

#[test]
fn omitted_field_waits_for_a_proved_dimension() {
    let mut s = start();
    let first = say(
        &mut s,
        "Je prépare un atelier pour huit personnes avec un budget maximum de 96 euros.",
    );
    assert_eq!(first["act"], "composite_goal");
    let ask = read(&mut s, "Finalement, 12.");
    assert_eq!(ask["act"], "goal_ask");
    let a = &ask["world"]["continuation"]["revision_binding"];
    assert_eq!(a["eligible"].as_array().unwrap().len(), 2);
    assert!(
        a["proof"]["why"]
            .as_array()
            .unwrap()
            .iter()
            .all(|q| q["verdict"] != "follows")
    );
    say(&mut s, "Merci !");
    let edit = say(&mut s, "Le nombre de personnes.");
    let b = &edit["world"]["continuation"];
    assert_eq!(edit["act"], "goal_change");
    assert_eq!(b["answers"][0], ask["turn_receipt"]["head"]);
    assert_eq!(b["root"], first["world"]["goal_graph"]["root_digest"]);
    assert_eq!(b["specification"]["numeric"]["numerator"], "12");
    s = turn(&json!({"op":"inspect","records":s["records"]})).unwrap();
    let check = read(&mut s, "Combien par personne ?");
    assert_eq!(
        check["world"]["continuation"]["allocation"]["per_person"],
        "8"
    );
    let current = read(&mut s, "Peux-tu résumer ?");
    assert!(current["text"].as_str().unwrap().contains("12 personnes"));
    let prev = read(&mut s, "Quelles étaient les contraintes avant ?");
    assert!(prev["text"].as_str().unwrap().contains("huit personnes"));
}

#[test]
fn deltas_and_hypotheses_preserve_the_real_version() {
    let mut s = start();
    say(&mut s, "On organise une rencontre pour cinq personnes.");
    let edit = say(&mut s, "Finalement nous serons huit.");
    assert_eq!(edit["act"], "goal_change");
    let v = &edit["turn_receipt"]["head"];
    let sim = read(&mut s, "Et si on était sept ?");
    assert_eq!(sim["act"], "goal_simulate");
    assert_eq!(
        sim["world"]["continuation"]["simulation"]["status"],
        "below"
    );
    let why = read(&mut s, "Pourquoi ?");
    assert_eq!(
        why["world"]["continuation"]["simulation"],
        sim["world"]["continuation"]["simulation"]
    );
    let wrong = read(&mut s, "Finalement 10 personnes au lieu de 6.");
    assert_eq!(wrong["world"]["continuation"]["status"], "unapplied");
    let delta = say(&mut s, "Ajoute deux personnes.");
    assert_eq!(delta["world"]["continuation"]["base_version"], *v);
    assert_eq!(
        delta["world"]["continuation"]["specification"]["numeric"]["numerator"],
        "10"
    );
}

#[test]
fn preference_requires_an_exact_option_and_replays() {
    let mut s = start();
    say(&mut s, "J’ai une armoire à fabriquer.");
    let pair = read(&mut s, "J’hésite entre le pin et le chêne.");
    assert_eq!(pair["act"], "goal_simulate");
    assert!(pair["world"]["continuation"]["simulation"]["selected"].is_null());
    say(&mut s, "Merci !");
    let choice = say(&mut s, "Je préfère le pin.");
    let evidence = &choice["world"]["continuation"]["choice_binding"];
    assert_eq!(evidence["episode"], pair["turn_receipt"]["head"]);
    assert_eq!(evidence["selected"], 0);
    let again = read(&mut s, "Avec du chêne ou du pin ?");
    assert_eq!(again["world"]["continuation"]["simulation"]["selected"], 1);
    assert_eq!(
        again["world"]["continuation"]["simulation"]["candidates"][0]["excluded"],
        false
    );
}

#[test]
fn labelled_prices_have_no_authority() {
    let mut s = start();
    say(
        &mut s,
        "Je voudrais organiser un trajet, budget maximum 24 euros.",
    );
    let pair = read(
        &mut s,
        "J’hésite entre le bus à 22,50 euros et le train à 28 euros.",
    );
    assert_eq!(pair["world"]["continuation"]["simulation"]["selected"], 0);
    assert_eq!(
        pair["world"]["continuation"]["simulation"]["candidates"][1]["excluded"],
        true
    );
}

#[test]
fn invited_total_and_tentative_unit_prices_are_distinct() {
    let mut s = start();
    let first = say(&mut s, "Je prépare un goûter pour six personnes.");
    let answer = say(&mut s, "42 euros.");
    assert_eq!(
        answer["world"]["continuation"]["answers"][0],
        first["turn_receipt"]["head"]
    );
    let quotation = read(&mut s, "Et à 8,25 euros par personne, ça passe ?");
    let total = &quotation["world"]["continuation"]["proposal_binding"]["total"];
    assert_eq!(total["numerator"], "99");
    assert_eq!(total["denominator"], "2");
    let comparison = &quotation["world"]["continuation"]["proposal_binding"]["comparison"];
    assert_eq!(comparison["status"], "reference_only");
    assert_eq!(comparison["difference"], "7,5");
    let draft = read(&mut s, "Tu me conseilles quoi ?");
    assert_eq!(
        draft["world"]["continuation"]["allocation"]["per_person"],
        "7"
    );
    assert_eq!(
        draft["world"]["continuation"]["base_version"],
        answer["turn_receipt"]["head"]
    );
}
#[test]
fn named_preference_is_not_a_global_taste() {
    let mut s = start();
    say(
        &mut s,
        "Je veux fabriquer une table. Je veux fabriquer un banc.",
    );
    let chosen = say(&mut s, "Pour la table, je préfère le pin.");
    assert_eq!(
        chosen["world"]["continuation"]["specification"]["kind"],
        "prefer_include"
    );
    let other = read(&mut s, "Pour le banc, quelles contraintes ?");
    assert!(!other["text"].as_str().unwrap().contains("pin"));
}
#[test]
fn no_implicit_project_from_negation_reports_or_counterfactuals() {
    for s in [
        "Je ne prépare pas de dîner.",
        "Elle organise un voyage.",
        "Il dit que je prépare une fête.",
        "Si on organisait une rencontre ?",
        "Je prépare peut-être un atelier.",
    ] {
        assert!(project_dialogue::start_preview(s).is_none());
    }
    let mut s = start();
    say(&mut s, "Je prépare une soirée pour six personnes.");
    for text in [
        "Paul dit que nous serons huit.",
        "Et si on était quatre ?",
        "Finalement neuf personnes ?",
    ] {
        let r = say(&mut s, text);
        assert!(
            r["turn_receipt"]["effects"]
                .as_array()
                .unwrap()
                .iter()
                .all(|effect| effect["kind"] != "directive")
        );
    }
}
