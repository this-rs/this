//! Public contract tests. These fixtures project a graph locally. The
//! browser qualification uses the host's actual OBrain readback instead.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}
fn next(s: &mut Value, t: &str) -> Value {
    let request = json!({"op":"turn","records":s["records"],"require_graph":true,
        "actual_graph":s["graph"],"input_mode":"text","text":t,"allow_public_research":false});
    let r = lab_turn(&request).unwrap();
    let prefix = s["records"].as_array().unwrap();
    assert_eq!(&r["records"].as_array().unwrap()[..prefix.len()], prefix);
    assert!(r["tool_request"].is_null() && r["avatar_request"].is_null());
    *s = r.clone();
    r
}
fn says(r: &Value, t: &str) {
    assert!(
        r["text"].as_str().unwrap().contains(t),
        "{} {}",
        r["act"],
        r["text"]
    );
}
fn read_only(r: &Value) {
    assert!(
        r["turn_receipt"]["effects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|effect| matches!(effect["kind"].as_str(), Some("episode" | "open_question")))
    );
}
#[test]
fn ambiguous_query_is_addressable_after_a_detour() {
    let mut s = start();
    next(&mut s, "Lina est née à Metz et Rose est née à Gap.");
    let q = next(&mut s, "Où est-elle née ?");
    assert_eq!(q["act"], "grounding_v3_ask");
    let id = q["turn_receipt"]["effects"][0]["id"].clone();
    assert!(id.is_string());
    read_only(&q);
    next(&mut s, "Merci.");
    let mut fork = s.clone();
    let a = next(&mut s, "Rose.");
    says(&a, "Gap");
    assert_eq!(a["world"]["answers"][0], id);
    assert_eq!(a["records"], next(&mut fork, "Rose.")["records"]);
    says(&next(&mut s, "Et Lina ?"), "Metz");
    assert!(next(&mut s, "Rose.")["world"]["answers"].is_null());
}
#[test]
fn an_ambiguous_assertion_requires_a_binding_before_any_effect() {
    let mut s = start();
    next(&mut s, "Éva est née à Pau et Maud est née à Lyon.");
    let q = next(&mut s, "Elle est née à Nice.");
    read_only(&q);
    assert_eq!(q["act"], "grounding_v3_ask");
    let mut original = s.clone();
    says(&next(&mut s, "Éva."), "Nice");
    says(&next(&mut s, "Où est née Maud ?"), "Lyon");
    says(&next(&mut original, "Où est née Éva ?"), "Pau");
}
#[test]
fn separate_location_fields_and_replay_a_corrected_schedule() {
    let mut s = start();
    next(&mut s, "Je suis né à Brest.");
    next(&mut s, "Maintenant j’habite à Tours.");
    says(&next(&mut s, "Où suis-je né ?"), "Brest");
    says(&next(&mut s, "Où est-ce que je vis ?"), "Tours");
    next(&mut s, "La réunion est prévue mardi.");
    next(&mut s, "Elle est décalée jeudi.");
    let live = next(&mut s, "Quand est prévue la réunion ?");
    says(&live, "jeudi");
    assert!(!live["text"].as_str().unwrap().contains("mardi"));
    let old = next(&mut s, "Et avant ?");
    says(&old, "mardi");
    read_only(&old);
}
#[test]
fn quantities_carry_their_derivation_and_cannot_cross_units_or_people() {
    let mut s = start();
    next(&mut s, "J’ai 7 cartes.");
    let r = next(&mut s, "J’en donne deux. Il m’en reste combien ?");
    says(&r, "5 cartes");
    let why = next(&mut s, "Pourquoi ?");
    says(&why, "7 cartes");
    assert_eq!(
        why["world"]["interpretation"]["facts"][0]["basis"],
        "computed_from_declared_change"
    );
    next(&mut s, "J’ai 12 livres.");
    let q = next(&mut s, "J’en ajoute deux.");
    read_only(&q);
    says(&next(&mut s, "Les cartes."), "7 cartes");
    says(&next(&mut s, "Combien de livres ai-je ?"), "12 livres");
    let unknown = next(&mut s, "Combien de livres a Nina ?");
    read_only(&unknown);
    assert!(!unknown["text"].as_str().unwrap().contains("12"));
}
#[test]
fn dimensions_do_not_leak_and_cycles_are_not_orders() {
    let mut s = start();
    next(&mut s, "Lina est plus rapide que Zoé.");
    next(&mut s, "Zoé est plus rapide que Lise.");
    let a = next(&mut s, "Qui est la plus lente ?");
    says(&a, "Lise");
    assert_eq!(a["world"]["interpretation"]["closure"]["known_holds"], true);
    assert_ne!(
        next(&mut s, "Qui est la plus âgée ?")["act"],
        "grounding_v3_recall"
    );
    next(&mut s, "Lise est plus rapide que Lina.");
    let cyclic = next(&mut s, "Qui est la plus rapide ?");
    assert_eq!(cyclic["act"], "grounding_v3_reserve");
    read_only(&cyclic);
}
#[test]
fn speculation_cannot_revise_active_commitments() {
    let mut s = start();
    next(&mut s, "Je suis née à Rennes.");
    for text in [
        "Il paraît que je suis née à Nice.",
        "Imaginons que je suis née à Rouen.",
        "Mon frère dit « Je suis né à Nancy ».",
        "Et si j’étais née à Angers ?",
    ] {
        read_only(&next(&mut s, text));
    }
    says(&next(&mut s, "Où suis-je née ?"), "Rennes");
}
