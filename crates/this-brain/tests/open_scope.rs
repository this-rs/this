//! Reopen the public record stream between each relation query.
#![cfg(feature = "lab-dialogue")]

use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}

fn turn(state: &mut Value, text: &str) -> String {
    let response = lab_turn(&json!({
        "op":"turn", "text":text, "input_mode":"text", "records":state["records"],
        "actual_graph":state["graph"], "require_graph":true, "allow_public_research":false
    }))
    .unwrap_or_else(|e| panic!("{text} / {e}"));
    let reply = response["text"].as_str().unwrap().to_owned();
    eprintln!("{text} -> {} {reply}", response["act"]);
    *state = response;
    reply
}

#[test]
fn a_new_predicate_does_not_select_an_option() {
    let mut s = start();
    turn(&mut s, "La veste est rouge et la cape est jaune.");
    turn(&mut s, "Finalement bleu.");
    assert_eq!(s["act"], "grounding_v8_ask");
    turn(&mut s, "La cape est sale.");
    assert_ne!(s["act"], "grounding_v8_revise");
    let answer = turn(&mut s, "Quelle est la couleur de la cape ?");
    assert!(answer.contains("jaune") && !answer.contains("bleu"));
}

#[test]
fn named_totals_do_not_cross_item_boundaries() {
    let mut s = start();
    turn(&mut s, "Je commande deux bols et trois verres.");
    let one = turn(&mut s, "Combien de bols en tout ?");
    assert!(one.contains("2 bols") && !one.contains("verres"));
    let unknown = turn(&mut s, "Combien de tasses au total ?");
    assert!(!unknown.contains("5 en tout") && !unknown.contains("3 verres"));
    let partial = turn(&mut s, "Combien de bols et de tasses en tout ?");
    assert!(!partial.contains("2 bols") && !partial.contains("5 en tout"));
    let all = turn(&mut s, "Combien en tout ?");
    assert!(all.contains('5') && all.contains("2 bols") && all.contains("3 verres"));
}

#[test]
fn a_follow_up_cannot_borrow_a_different_subject() {
    let mut s = start();
    turn(&mut s, "La veste est rouge.");
    assert!(turn(&mut s, "De quelle couleur est la veste ?").contains("rouge"));
    let unknown = turn(&mut s, "Et la couleur du manteau ?");
    assert!(!unknown.contains("rouge"));
    assert_ne!(s["act"], "grounding_v8_recall");
}

#[test]
fn a_confirmation_has_a_witness_but_no_new_historical_value() {
    let mut s = start();
    turn(&mut s, "La veste est rouge.");
    let before = "De quelle couleur était la veste avant ?";
    assert!(!turn(&mut s, before).contains("rouge"));
    turn(&mut s, "La veste est bleue.");
    turn(&mut s, "La veste est bleue.");
    let old = turn(&mut s, before);
    assert!(old.contains("rouge") && !old.contains("bleue"));
    turn(&mut s, "La veste est verte.");
    assert!(turn(&mut s, before).contains("bleue"));
    let first = turn(&mut s, "De quelle couleur était la veste au départ ?");
    assert!(first.contains("rouge") && !first.contains("verte"));
}
