//! Only the persisted public turn contract crosses these boundaries.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}
fn ask(s: &mut Value, text: &str) -> String {
    let request = json!({"op":"turn","records":s["records"],"text":text,"actual_graph":s["graph"],"require_graph":true});
    let next = lab_turn(&request).unwrap_or_else(|e| panic!("{text} / {e}"));
    assert!(next["tool_request"].is_null() && next["avatar_request"].is_null());
    let out = next["text"].as_str().unwrap().to_owned();
    eprintln!("{text} -> {} / {out}", next["act"]);
    *s = next;
    out
}
fn reopen(s: &mut Value) {
    *s = lab_turn(&json!({"op":"inspect","records":s["records"]})).unwrap()
}
fn begin(s: &mut Value) {
    ask(s, "Ma valise rouge est chez Léa.");
    ask(s, "Ma valise verte est chez Max.");
    assert!(ask(s, "Où est ma valise ?").contains("verte"));
    assert_eq!(
        s["world"]["choice"]["versions"].as_array().unwrap().len(),
        2
    );
}
fn readonly(s: &Value) {
    assert!(
        s["turn_receipt"]["effects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["kind"] == "episode")
    )
}

#[test]
fn the_previous_clarification_is_not_replaced_by_a_social_turn() {
    let mut s = start();
    begin(&mut s);
    let versions = s["world"]["choice"]["versions"].clone();
    let root = s["turn_receipt"]["head"].clone();
    for _ in 0..10 {
        ask(&mut s, "Merci.");
    }
    ask(&mut s, "La radio dit « Ma valise verte est à Lille ».");
    ask(&mut s, "Ça va.");
    reopen(&mut s);
    assert!(ask(&mut s, "La verte.").contains("Max"));
    assert_eq!(s["world"]["choice"]["versions"], versions);
    assert_eq!(s["world"]["choice"]["root"], root);
    readonly(&s);
    assert!(ask(&mut s, "Non, l’autre.").contains("Léa"));
    readonly(&s);
}
#[test]
fn narrow_a_domain_and_then_repair_the_binding() {
    let mut s = start();
    ask(&mut s, "Ma valise grise est chez Sam.");
    begin_three(&mut s);
    assert!(ask(&mut s, "Pas la rouge.").contains("verte"));
    assert_eq!(
        s["world"]["choice"]["eligible"].as_array().unwrap().len(),
        2
    );
    assert_eq!(
        s["world"]["interpretation"]["refinement"]["forms"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    readonly(&s);
    ask(&mut s, "Bonjour !");
    reopen(&mut s);
    assert!(ask(&mut s, "La verte.").contains("Max"));
    assert!(ask(&mut s, "En fait la rouge.").contains("Léa"));
    readonly(&s);
}
fn begin_three(s: &mut Value) {
    ask(s, "Ma valise rouge est chez Léa.");
    ask(s, "Ma valise verte est chez Max.");
    assert!(ask(s, "Où est ma valise ?").contains("grise"))
}

#[test]
fn a_new_entity_cannot_join_an_older_domain() {
    let mut s = start();
    begin(&mut s);
    ask(&mut s, "Ma valise verte miniature est chez Tom.");
    let got = ask(&mut s, "La verte.");
    assert!(got.contains("Max") && !got.contains("Tom"));
    readonly(&s)
}

#[test]
fn two_questions_can_remain_open_without_crossing_their_mutations() {
    let mut s = start();
    begin(&mut s);
    ask(&mut s, "Ma veste noire est chez Paul.");
    ask(&mut s, "Ma veste jaune est chez Ana.");
    assert!(ask(&mut s, "Où est ma veste ?").contains("noire"));
    reopen(&mut s);
    assert!(ask(&mut s, "La verte.").contains("Max"));
    assert!(ask(&mut s, "La noire.").contains("Paul"));
    readonly(&s);
}

#[test]
fn a_stale_pending_move_never_replaces_a_newer_declaration() {
    let mut s = start();
    ask(&mut s, "Ma valise rouge est chez Léa.");
    ask(&mut s, "Ma valise verte est chez Max.");
    assert!(ask(&mut s, "Finalement j’ai glissé ma valise dans mon sac.").contains("verte"));
    ask(&mut s, "J’ai glissé ma valise verte dans le coffre.");
    ask(&mut s, "La verte.");
    readonly(&s);
    assert!(ask(&mut s, "Où est ma valise verte ?").contains("coffre"));
}

#[test]
fn an_ordinal_cannot_both_pick_an_option_and_move_a_suitcase() {
    for choices in [
        "Le concert est mardi ou mercredi.",
        "J’hésite entre le tango et la valse.",
    ] {
        let mut s = start();
        ask(&mut s, "Ma valise rouge est chez Léa.");
        ask(&mut s, "Ma valise verte est chez Max.");
        ask(&mut s, "Finalement j’ai glissé ma valise dans mon sac.");
        ask(&mut s, choices);
        ask(&mut s, "La deuxième.");
        readonly(&s);
        assert!(ask(&mut s, "Où est ma valise verte ?").contains("Max"));
        assert!(ask(&mut s, "Où est ma valise rouge ?").contains("Léa"));
    }
}

#[test]
fn compound_edits_are_atomic_across_an_aside() {
    let mut s = start();
    ask(&mut s, "Je veux faire une liste de courses.");
    ask(&mut s, "Des oranges et du sucre.");
    ask(&mut s, "Bonjour !");
    ask(&mut s, "Retire les oranges et enlève la semoule.");
    let got = ask(&mut s, "Relis la liste.");
    assert!(got.contains("oranges") && got.contains("sucre") && !got.contains("semoule"));
    ask(&mut s, "Remplace le sucre par du sel et ajoute du poivre.");
    reopen(&mut s);
    let got = ask(&mut s, "Relis la liste.");
    let active = got.split('.').next().unwrap();
    assert!(
        active.contains("oranges")
            && active.contains("sel")
            && active.contains("poivre")
            && !active.contains("sucre")
    );
    readonly(&s)
}

#[test]
fn revising_the_actor_is_not_a_new_value_for_the_current_fact() {
    for (facts, question, first, reply, want) in [
        (
            "Nora habite à Paris et Léa habite à Lyon.",
            "Elle habite où ?",
            "Léa.",
            "Non, Nora.",
            "Paris",
        ),
        (
            "Lina est née à Lyon et Noa est née à Pau.",
            "Où est-elle née ?",
            "Lina.",
            "Non, l’autre.",
            "Pau",
        ),
    ] {
        let mut s = start();
        ask(&mut s, facts);
        assert!(ask(&mut s, question).contains(" ou "));
        ask(&mut s, "Merci.");
        assert!(ask(&mut s, first).contains("Lyon"));
        ask(&mut s, "Bonjour !");
        reopen(&mut s);
        assert!(ask(&mut s, reply).contains(want));
        assert_eq!(
            s["world"]["evidence"]["relation"]["object"]
                .as_str()
                .unwrap()
                .trim_start_matches("à "),
            want
        );
        assert_eq!(
            s["world"]["interpretation"]["refinement"]["forms"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        readonly(&s);
        reopen(&mut s)
    }
}
