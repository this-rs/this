//! Admission and replay of withdrawn, qualified and locally protected edits.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}

fn step(state: &mut Value, text: &str) -> String {
    let output = lab_turn(&json!({"op":"turn","records":state["records"],"text":text,
        "input_mode":"text", "actual_graph":state["graph"],"require_graph":true,
        "allow_public_research":false}))
    .unwrap();
    let prefix = state["records"].as_array().unwrap();
    let records = output["records"].as_array().unwrap();
    assert_eq!(&records[..prefix.len()], prefix);
    assert!(output["tool_request"].is_null() && output["avatar_request"].is_null());
    // Reopen via the verifier; checking only the immediate reply would
    // miss a replay that discarded the rejection or changed its target.
    lab_turn(
        &json!({"op":"inspect","records":records,"actual_graph":output["graph"],
        "require_graph":true}),
    )
    .unwrap();
    let answer = output["text"].as_str().unwrap().to_owned();
    *state = output;
    answer
}

#[test]
fn an_unaddressed_prohibition_scopes_the_whole_revision() {
    for input in [
        "Le rendez-vous est déplacé à 16 h, mais ne change rien.",
        "On passe à 16 h finalement — n’en tiens pas compte.",
        "Le rendez-vous avec Farah est reporté à 16 h. Ne modifiez surtout rien.",
        "En fait le rendez-vous est à 16 h, je retire cette correction.",
    ] {
        let mut state = start();
        step(&mut state, "Rendez-vous avec Farah mardi à 10 h.");
        let len = state["records"].as_array().unwrap().len();
        step(&mut state, input);
        assert_eq!(state["act"], "grounding_v7_withhold", "{input}");
        assert_eq!(state["records"].as_array().unwrap().len(), len + 1);
        assert!(state["world"]["references"]["selected"].is_null());
        let roles = &state["world"]["interpretation"]["conclusion"]["roles"];
        assert_eq!(roles["reason"], "withdrawn");
        let offset = |key: &str| roles[key].as_str().unwrap().parse::<usize>().unwrap();
        assert!(!input[offset("guard_start")..offset("guard_end")].is_empty());
        let reply = step(&mut state, "Quand est le rendez-vous avec Farah ?");
        assert!(
            reply.contains("10 h") && !reply.contains("16 h"),
            "{input} -> {reply}"
        );
    }
}

#[test]
fn qualified_replacement_never_becomes_the_last_confirmed_time() {
    for input in [
        "Finalement la réunion est décalée à 14 h, en théorie.",
        "J’ai appris que la réunion est reportée à 14 h.",
        "Ce sera à 14 h finalement (à confirmer).",
    ] {
        let mut state = start();
        step(&mut state, "La réunion est prévue lundi à 9 h.");
        step(&mut state, input);
        assert_eq!(state["act"], "grounding_v7_withhold", "{input}");
        assert_eq!(
            state["world"]["interpretation"]["conclusion"]["roles"]["reason"],
            "unconfirmed"
        );
        let reply = step(&mut state, "Quand est la réunion ?");
        assert!(
            reply.contains("9 h") && !reply.contains("14 h"),
            "{input} -> {reply}"
        );
    }
}

#[test]
fn the_topic_of_a_preservation_clause_cannot_steal_a_later_revision() {
    for reversed in [false, true] {
        let mut state = start();
        let other = "Rendez-vous avec Mathis vendredi à 16 h.";
        if reversed {
            step(&mut state, other);
        }
        step(&mut state, "Rendez-vous avec Lucie mardi à 9 h.");
        let target = state["records"].as_array().unwrap().last().unwrap()["digest"].clone();
        if !reversed {
            step(&mut state, other);
        }
        let input =
            "Pour Mathis, rien ne change. Lucie vient de m’appeler, ce sera à 12 h finalement.";
        step(&mut state, input);
        assert_eq!(state["act"], "grounding_v7_scoped_revise");
        assert_eq!(state["world"]["references"]["selected"]["target"], target);
        let trace = &state["world"]["interpretation"];
        assert!(
            trace["refinement"]["forms"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["roles"]["incompatible"] == "preserved_by_speaker")
        );
        let roles = &trace["conclusion"]["roles"];
        let offset = |key: &str| roles[key].as_str().unwrap().parse::<usize>().unwrap();
        assert_eq!(
            &input[offset("locator_start")..offset("locator_end")],
            "Lucie vient de m’appeler"
        );
        let reply = step(&mut state, "Quand est le rendez-vous avec Lucie ?");
        assert!(reply.contains("12 h") && !reply.contains("9 h"), "{reply}");
        let other = step(&mut state, "Et celui avec Mathis ?");
        assert!(other.contains("16 h") && !other.contains("12 h"), "{other}");
    }
}

#[test]
fn withdrawal_invalidates_a_pending_time_before_any_later_binding() {
    let mut state = start();
    step(&mut state, "Départ lundi à 8 h et retour samedi à 17 h.");
    let reply = step(
        &mut state,
        "Je suis dans le train. Finalement ce sera à 13 h.",
    );
    assert!(reply.contains('?'), "{reply}");
    step(&mut state, "Je retire cette correction.");
    assert_eq!(state["act"], "grounding_v7_withhold");
    step(&mut state, "Merci.");
    step(&mut state, "Je parlais du retour.");
    let reply = step(&mut state, "Et le retour, c’est quand ?");
    assert!(reply.contains("17 h") && !reply.contains("13 h"), "{reply}");
}
