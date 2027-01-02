//! Local native projection. All responses must replay against the actual prefix.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}
fn next(state: &mut Value, text: &str) -> Value {
    let result=lab_turn(&json!({"op":"turn","records":state["records"],"require_graph":true,"actual_graph":state["graph"],"input_mode":"text","text":text,"allow_public_research":false})).unwrap_or_else(|e|panic!("{text} : {e}"));
    let prefix = state["records"].as_array().unwrap();
    assert_eq!(
        &result["records"].as_array().unwrap()[..prefix.len()],
        prefix
    );
    assert!(result["tool_request"].is_null() && result["avatar_request"].is_null());
    eprintln!("{text} -> {} {}", result["act"], result["text"]);
    *state = result.clone();
    result
}
fn read(s: &mut Value, text: &str) -> Value {
    let result = next(s, text);
    let writes = result["turn_receipt"]["effects"].as_array().unwrap();
    assert_eq!(writes.len(), 1, "{text} : {writes:?}");
    assert_eq!(writes[0]["kind"], "episode");
    result
}

#[test]
fn separate_inline_duration_quantity_and_money() {
    let mut s = start();
    let a = next(
        &mut s,
        "Peux-tu m’aider à organiser une sortie pour 6 personnes en 2 jours avec un budget maximum de 90 euros ?",
    );
    assert_eq!(a["act"], "composite_goal");
    let g = &a["world"]["goal_graph"];
    assert_eq!(g["goal"]["topic"], "une sortie");
    let specs = g["constraints"].as_array().unwrap();
    assert_eq!(specs.len(), 3);
    assert_eq!(specs[0]["numeric"]["unit"], "personne");
    assert_eq!(specs[1]["numeric"]["unit"], "jour");
    assert_eq!(specs[2]["numeric"]["currency"], "EUR");
    assert_eq!(
        read(&mut s, "À 91 euros, ça passe ?")["world"]["goal_spec_query"]["result"]["status"],
        "above_cap"
    );
    let b = read(&mut s, "Et si on passait à 75,50 ?");
    assert_eq!(
        b["world"]["continuation"]["simulation"]["absolute_difference"],
        json!({"numerator":"29","denominator":"2"})
    );
    assert_eq!(
        read(&mut s, "Et pour 8 personnes ?")["world"]["continuation"]["simulation"]["status"],
        "above"
    );
    assert_eq!(
        read(&mut s, "Quelles contraintes ?")["world"]["goal_revision"]["operation"]["constraints"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}
#[test]
fn simulation_explanation_requires_identical_goal_and_version() {
    let mut s = start();
    let a = next(
        &mut s,
        "Je veux aménager un jardin, budget maximum 180 euros. Je souhaite organiser un repas, budget maximum 48 dollars.",
    );
    let roots = &a["world"]["act_dispatch"]["roots"];
    let b = read(&mut s, "Pour le premier projet, budget 145 ?");
    let first = &b["world"]["continuation"];
    assert_eq!(
        first["simulation"]["candidate"]["numeric"]["currency"],
        "EUR"
    );
    let mut mismatch = s.clone();
    let wrong = read(&mut mismatch, "Pour le second, pourquoi ?");
    assert_eq!(wrong["world"]["continuation"]["status"], "scope_mismatch");
    assert!(wrong["world"]["continuation"]["simulation"].is_null());
    next(&mut s, "Merci !");
    let why = read(&mut s, "Pourquoi ?");
    let c = &why["world"]["continuation"];
    assert_eq!(c["explains"], b["turn_receipt"]["head"]);
    assert_eq!(c["simulation"], first["simulation"]);
    assert_eq!(c["root"], roots[0]["digest"]);
    let other = read(&mut s, "Pour l’autre, budget 52 ?");
    assert_eq!(other["world"]["continuation"]["root"], roots[1]["digest"]);
    assert_eq!(
        other["world"]["continuation"]["simulation"]["candidate"]["numeric"]["currency"],
        "USD"
    );
}
#[test]
fn explicit_alternatives_use_preferences_without_promoting_them() {
    let mut s = start();
    next(&mut s, "J’envisage de monter une étagère.");
    next(&mut s, "Si tu peux, évite le métal.");
    let options = read(&mut s, "Avec du métal ou du pin ?");
    let comparison = &options["world"]["continuation"]["simulation"];
    assert_eq!(comparison["selected"], 1);
    assert_eq!(comparison["candidates"][0]["excluded"], false);
    assert_eq!(
        read(&mut s, "Pourquoi ce choix ?")["world"]["continuation"]["simulation"],
        *comparison
    );
    let trade = read(&mut s, "Et si on utilisait du métal ?");
    assert_eq!(
        trade["world"]["continuation"]["simulation"]["status"],
        "preference_tradeoff"
    );
    let tied = read(&mut s, "Avec du pin ou du chêne ?");
    assert!(tied["world"]["continuation"]["simulation"]["selected"].is_null());
    assert_eq!(
        tied["world"]["continuation"]["simulation"]["status"],
        "alternatives"
    );
}
#[test]
fn pending_unit_survives_social_turn_but_closes_after_answer() {
    let mut s = start();
    next(&mut s, "Mon objectif est d’apprendre le dessin.");
    let q = read(&mut s, "Et si le budget était de 50 ?");
    assert_eq!(q["act"], "goal_ask");
    next(&mut s, "Merci !");
    let resume = read(&mut s, "Des euros.");
    assert_eq!(
        resume["world"]["continuation"]["answers"][0],
        q["turn_receipt"]["head"]
    );
    assert_ne!(next(&mut s, "En dollars.")["act"], "goal_simulate");
}
#[test]
fn negative_bound_and_equal_shares_are_project_local() {
    let mut s = start();
    let project = next(
        &mut s,
        "Je voudrais organiser un atelier pour six personnes.",
    );
    assert_eq!(
        project["world"]["goal_graph"]["constraints"][0]["numeric"]["numerator"],
        "6"
    );
    let cap = next(&mut s, "Il ne faudrait pas dépasser 25 euros.");
    assert_eq!(
        cap["world"]["goal_revision"]["operation"]["added"]["numeric"]["mode"],
        "cap"
    );
    let summary = read(&mut s, "Peux-tu résumer ?");
    let text = summary["text"].as_str().unwrap();
    assert!(
        text.contains("atelier") && text.contains("six personnes") && text.contains("25 euros")
    );
    let share = read(&mut s, "Ça fait combien par personne ?");
    let allocation = &share["world"]["continuation"]["allocation"];
    assert_eq!(allocation["per_person"], "4,16");
    assert_eq!(allocation["remainder"], "0,04");
    let choices = read(&mut s, "Propose deux options.");
    let first = read(&mut s, "La première.");
    assert_eq!(first["world"]["continuation"]["selected"], 0);
    assert_eq!(
        first["world"]["continuation"]["answers"][0],
        choices["turn_receipt"]["head"]
    );
    assert_eq!(
        first["world"]["continuation"]["base_version"],
        cap["turn_receipt"]["head"]
    );
}
