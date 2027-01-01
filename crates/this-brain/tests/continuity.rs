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

#[test]
fn same_operator_composes_with_different_roots_units_and_valences() {
    for (topic, unit, code) in [
        ("un établi", "euros", "EUR"),
        ("une maquette", "dollars", "USD"),
    ] {
        let mut s = start();
        next(
            &mut s,
            &format!("Je veux fabriquer {topic}, budget maximum 65,50 {unit}."),
        );
        let a = next(&mut s, "Merci beaucoup, et sans métal si possible.");
        assert_eq!(a["act"], "goal_change");
        assert_eq!(
            a["world"]["continuation"]["specification"]["kind"],
            "prefer_exclude"
        );
        let b = next(&mut s, "Et si budget 60 ?");
        read_only(&b);
        let receipt = &b["world"]["continuation"];
        assert_eq!(receipt["binding"]["inherited_currency"], code);
        assert_eq!(receipt["binding"]["scales"].as_array().unwrap().len(), 3);
        assert_eq!(receipt["base_version"], a["turn_receipt"]["head"]);
        assert_eq!(
            receipt["simulation"]["absolute_difference"],
            json!({"numerator":"11","denominator":"2"})
        );
        assert_eq!(receipt["simulation"]["status"], "below");
        let current = next(&mut s, "Quelles contraintes ?");
        let answer = current["text"].as_str().unwrap();
        assert!(answer.contains("65,50") && answer.contains("métal") && !answer.contains("60"));
        let edit = next(&mut s, &format!("Finalement, budget maximum 40 {unit}."));
        let c = next(&mut s, "Et si budget 60 ?");
        let revision = &c["world"]["continuation"];
        assert_eq!(revision["simulation"]["status"], "above");
        assert_ne!(
            receipt["simulation"]["dependencies"],
            revision["simulation"]["dependencies"]
        );
        assert_eq!(revision["base_version"], edit["turn_receipt"]["head"]);
        let previous = next(&mut s, "Quelles étaient les contraintes avant ?");
        assert!(previous["text"].as_str().unwrap().contains("65,50"));
    }
}

#[test]
fn no_currency_defaults_and_no_stale_implicit_answer() {
    let mut s = start();
    next(&mut s, "Je veux créer un meuble.");
    let a = next(&mut s, "Et si budget 37 ?");
    read_only(&a);
    assert_eq!(a["world"]["continuation"]["status"], "currency");
    assert!(
        a["world"]["continuation"]["binding"]["returned"]
            .as_u64()
            .unwrap()
            > 0
    );
    let b = next(&mut s, "En dollars.");
    read_only(&b);
    assert_eq!(
        b["world"]["continuation"]["answers"][0],
        a["turn_receipt"]["head"]
    );
    assert_eq!(
        b["world"]["continuation"]["simulation"]["candidate"]["numeric"]["currency"],
        "USD"
    );
    assert_ne!(next(&mut s, "En euros.")["act"], "goal_simulate");
    let mut s = a;
    next(&mut s, "Changeons de sujet.");
    assert_ne!(next(&mut s, "En euros.")["act"], "goal_simulate");
}

#[test]
fn ask_for_a_real_choice_and_consume_it_once() {
    let mut s = start();
    next(
        &mut s,
        "Je veux construire un abri. Je veux apprendre les étoiles.",
    );
    let a = next(&mut s, "Merci, avec des illustrations si possible.");
    read_only(&a);
    assert_eq!(a["world"]["continuation"]["status"], "referent");
    assert_eq!(
        a["world"]["continuation"]["binding"]["alternatives"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let b = next(&mut s, "Le deuxième.");
    assert_eq!(b["act"], "goal_change");
    assert_eq!(
        b["world"]["continuation"]["answers"][0],
        a["turn_receipt"]["head"]
    );
    assert!(b["text"].as_str().unwrap().contains("étoiles"));
    let first = next(&mut s, "Pour le premier, quelles contraintes ?");
    assert!(!first["text"].as_str().unwrap().contains("illustrations"));
    assert_ne!(next(&mut s, "Le premier.")["act"], "goal_change");
}

#[test]
fn uncertain_content_and_partial_commands_never_become_specifications() {
    for input in [
        "« Avec du pin si possible. »",
        "Tom prétend que le bois est rouge.",
        "Merci, et avec des plaquettes puis ouvre la caméra.",
        "Et si budget 21 dollars ?",
        "Et avec du fer ?",
    ] {
        let mut s = start();
        next(
            &mut s,
            "Je veux fabriquer un meuble, budget maximum 25 euros.",
        );
        let result = next(&mut s, input);
        for effect in result["turn_receipt"]["effects"].as_array().unwrap() {
            assert!(
                matches!(effect["kind"].as_str(), Some("episode" | "open_question")),
                "{input}: {effect}"
            );
        }
        if input.contains("dollars") {
            assert_eq!(
                result["world"]["continuation"]["simulation"]["status"],
                "incomparable_currency"
            )
        }
    }
}

#[test]
fn negative_followup_and_recall_keep_the_speakers_distinct() {
    let mut s = start();
    next(&mut s, "Bonjour !");
    let a = next(&mut s, "Pas très bien, et toi ?");
    let b = next(&mut s, "Je suis fatiguée.");
    assert_eq!(b["act"], "social_continue");
    assert_ne!(a["text"], b["text"]);
    let recall = next(&mut s, "Tu te souviens de ce que je viens de dire ?");
    read_only(&recall);
    assert_eq!(
        recall["world"]["social_continuity"]["prior_episode"],
        b["turn_receipt"]["head"]
    );
    assert!(recall["text"].as_str().unwrap().contains("fatiguée"));
    assert_eq!(recall["self"]["observations"], 0);
}

#[test]
fn amount_answers_a_price_question_without_replacing_a_cap() {
    let mut s = start();
    next(&mut s, "Je veux créer un meuble, budget maximum 70 euros.");
    next(&mut s, "Merci, et avec du bois si possible.");
    let question = next(&mut s, "Et ensuite ?");
    let answer = next(&mut s, "73,50 euros.");
    read_only(&answer);
    assert_eq!(
        answer["world"]["continuation"]["answers"][0],
        question["turn_receipt"]["head"]
    );
    assert_eq!(
        answer["world"]["continuation"]["comparison"]["status"],
        "above_cap"
    );
    assert!(
        next(&mut s, "Quelles contraintes ?")["text"]
            .as_str()
            .unwrap()
            .contains("70 euros")
    );
}

#[test]
fn indirect_and_conditional_modifiers_are_not_user_commitments() {
    for s in [
        "Merci, et avec du bois d’après Luc.",
        "Merci, et avec du bois à titre d’hypothèse.",
        "Le maire déclare que l’eau est verte.",
        "Merci, et avec du bois à titre d’exemple.",
        "Paul disait qu’il est malade.",
        "Et avec du bois comme l’affirme mon voisin.",
        "Avec du chêne en supposant qu’on en trouve.",
        "Avec 'de la soie' si possible.",
        "Et avec du fer si on a de la place.",
        "Merci, et avec un accès à mes mails.",
        "Merci, et ouvre la caméra.",
        "Si le budget est réduit, on s’adapte.",
        "Et si le budget est limité à 300 euros.",
        "Et avec du bois — ne retiens rien.",
        "Merci, et avec du beau bois que j’exclus.",
        "Merci, et avec du métal comme alternative.",
    ] {
        let mut state = start();
        next(
            &mut state,
            "Je veux créer un meuble, budget maximum 70 euros.",
        );
        let refused = next(&mut state, s);
        read_only(&refused);
        assert!(refused["act"].as_str().unwrap().starts_with("scope_"));
        let recalled = next(&mut state, "Quelles contraintes ?");
        assert!(
            recalled["text"].as_str().unwrap().contains("70 euros"),
            "{s}"
        );
    }
}
