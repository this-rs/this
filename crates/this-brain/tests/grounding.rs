//! Native transition invariants. These graph projections are local fixtures.
//! The separate replay example consumes genuine host readback.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}
fn next(state: &mut Value, text: &str) -> Value {
    let result=lab_turn(&json!({"op":"turn","records":state["records"],"require_graph":true,
        "actual_graph":state["graph"],"input_mode":"text","text":text,"allow_public_research":false})).unwrap();
    let prefix = state["records"].as_array().unwrap();
    assert_eq!(
        &result["records"].as_array().unwrap()[..prefix.len()],
        prefix
    );
    assert!(result["tool_request"].is_null() && result["avatar_request"].is_null());
    *state = result.clone();
    result
}
fn read_only(result: &Value) {
    let changes = result["turn_receipt"]["effects"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["kind"], "episode");
}

fn says(r: &Value, part: &str) {
    assert!(
        r["text"].as_str().unwrap().contains(part),
        "expected {part} in {} ({})",
        r["text"],
        r["act"]
    );
}

#[test]
fn resolve_a_role_cross_an_aside_then_recover_the_correct_version() {
    let mut s = start();
    next(&mut s, "Je m’appelle Dario, mon père s’appelle Karim.");
    next(&mut s, "Il habite à Lyon.");
    next(&mut s, "J’habite à Bordeaux.");
    let a = next(&mut s, "Où vit Karim ?");
    says(&a, "Karim habite à Lyon");
    read_only(&a);
    let proof = &a["world"]["interpretation"];
    assert_eq!(proof["actors"]["selection"]["known_holds"], true);
    assert_eq!(
        proof["facts"][0]["derivation"]["proof"]["why"][0]["verdict"],
        "follows"
    );
    says(&next(&mut s, "Et moi ?"), "Bordeaux");
    next(&mut s, "En fait, j’habite à Toulouse.");
    says(&next(&mut s, "Et avant ?"), "Bordeaux");
    next(&mut s, "Karim habite à Poitiers.");
    let past = next(&mut s, "Où habitais-je avant ?");
    says(&past, "Bordeaux");
    assert!(past["world"]["interpretation"]["history"]["retracted"].is_string());
    says(&next(&mut s, "Où vit Karim ?"), "Poitiers");
}

#[test]
fn resolve_ambiguity_before_committing_or_answering() {
    for prompt in ["Où habite-t-elle ?", "Elle aime la danse."] {
        let mut s = start();
        next(&mut s, "Jules habite à Paris et Sarah habite au Mans.");
        let q = next(&mut s, prompt);
        assert_eq!(q["act"], "grounding_ask");
        let delta = q["records"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .nth(1)
            .unwrap();
        assert_eq!(delta["body"]["kind"], "open_question");
        let reply = next(&mut s, "Sarah.");
        assert_eq!(reply["world"]["answers"][0], delta["digest"]);
        if prompt.ends_with('?') {
            read_only(&reply);
            says(&reply, "Mans");
        } else {
            says(&next(&mut s, "Qui aime la danse ?"), "Sarah");
        }
    }
}

#[test]
fn revisions_change_only_dependent_totals() {
    let mut s = start();
    next(&mut s, "Marius pèse 38 kg et Emma pèse 41 kg.");
    says(&next(&mut s, "Qui est le plus lourd ?"), "Emma");
    says(&next(&mut s, "Quel est l’écart ?"), "3 kg");
    next(&mut s, "La prune coûte 3 euros et le melon coûte 4 euros.");
    let a = next(&mut s, "Quel est le prix total ?");
    let first = &a["world"]["interpretation"]["computation"];
    assert_eq!(first["numerator"], "7");
    next(&mut s, "Correction, la prune coûte 6 euros.");
    let b = next(&mut s, "Quel est le prix total ?");
    let second = &b["world"]["interpretation"]["computation"];
    assert_eq!(second["numerator"], "10");
    assert_ne!(first["dependencies"], second["dependencies"]);
    says(&next(&mut s, "Quel est le poids total ?"), "79 kg");
}

#[test]
fn never_promote_an_embedded_fact_or_erase_an_unrelated_value() {
    let mut s = start();
    read_only(&next(&mut s, "La radio annonce qu'il fera beau."));
    let r = next(&mut s, "Penses-tu que c’est vrai ?");
    read_only(&r);
    assert_eq!(r["world"]["interpretation"]["status"], "unconfirmed");
    for t in [
        "Marie préfère le thé si tu l’invites.",
        "Marie préfère le thé et ouvre la caméra.",
        "« J’habite à Berlin. »",
    ] {
        let r = next(&mut s, t);
        assert!(
            r["turn_receipt"]["effects"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| matches!(e["kind"].as_str(), Some("episode" | "open_question")))
        );
    }
    next(&mut s, "J’habite à Lyon.");
    next(&mut s, "Je n’habite pas à Paris.");
    says(&next(&mut s, "Où est-ce que j’habite ?"), "Lyon");
    next(&mut s, "J’aime le thé.");
    next(&mut s, "Je déteste le café.");
    next(&mut s, "Non, je préfère le chocolat.");
    let r = next(&mut s, "Quels sont mes goûts ?");
    for name in ["thé", "café", "chocolat"] {
        says(&r, name)
    }
}

#[test]
fn locations_time_order_and_ellipsis_preserve_the_referent() {
    let mut s = start();
    next(&mut s, "J'ai posé les clés sous le tapis.");
    says(&next(&mut s, "Où sont mes clés ?"), "sous le tapis");
    next(&mut s, "En fait, dans le tiroir.");
    says(&next(&mut s, "Où sont les clés ?"), "tiroir");
    says(&next(&mut s, "Et avant ?"), "sous le tapis");
    next(
        &mut s,
        "Le cours commence à 14h30 et la séance commence à 17h.",
    );
    let order = next(&mut s, "Quel est le premier ?");
    assert_eq!(
        order["world"]["interpretation"]["computation"]["difference_minutes"],
        150
    );
    next(&mut s, "Mon ami s’appelle Malik.");
    next(&mut s, "Il adore le riz.");
    next(&mut s, "Moi aussi.");
    let r = next(&mut s, "Qu’est-ce qu’on aime ?");
    says(&r, "Malik");
    says(&r, "Tu adores le riz");
}
