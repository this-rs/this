//! Public ABI checks for source-bound contrast sets.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}

fn ask(s: &mut Value, text: &str) -> String {
    *s=lab_turn(&json!({"op":"turn","records":s["records"],"text":text,"actual_graph":s["graph"],"require_graph":true})).unwrap_or_else(|e|panic!("{text} / {e}"));
    let reply = s["text"].as_str().unwrap().to_string();
    eprintln!("{text} -> {} / {reply}", s["act"]);
    assert!(s["tool_request"].is_null() && s["avatar_request"].is_null());
    reply
}
fn reopen(s: &mut Value) {
    *s = lab_turn(&json!({"op":"inspect","records":s["records"]})).unwrap();
}
fn forms(s: &Value) -> &[Value] {
    assert!(
        s["turn_receipt"]["effects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|effect| effect["kind"] == "episode")
    );
    s["world"]["interpretation"]["refinement"]["forms"]
        .as_array()
        .unwrap()
}

#[test]
fn replacing_a_description_keeps_its_member_and_its_sibling() {
    for introduction in [
        "Il y a deux sacs, un rouge et un gris.",
        "Voici deux sacs : un gris et un rouge.",
    ] {
        let mut s = start();
        ask(&mut s, introduction);
        let root = s["turn_receipt"]["head"].clone();
        assert_eq!(
            s["world"]["interpretation"]["conclusion"]["operation"],
            "entity_group"
        );
        let text = ask(&mut s, "Le rouge a une poche, le gris une sangle.");
        assert!(text.contains("poche") && text.contains("sangle"));
        let previous = s["turn_receipt"]["head"].clone();
        assert_eq!(forms(&s).len(), 2);
        let answer = ask(&mut s, "Celui avec la poche, il est de quelle couleur ?");
        assert!(answer.contains("rouge") && !answer.contains("gris"));
        assert_eq!(forms(&s).len(), 2);
        ask(&mut s, "Bonjour !");
        reopen(&mut s);
        let correction = ask(
            &mut s,
            "Je me suis trompé, c’est un ruban en soie à la place de la poche.",
        );
        assert!(
            correction.contains("rouge")
                && correction.contains("ruban")
                && !correction.contains("sangle")
        );
        assert_eq!(forms(&s).len(), 2);
        let chosen = &s["world"]["references"]["selected"];
        assert_eq!(chosen["target"], root);
        assert_eq!(chosen["predecessor"], previous);
        let revised = s["turn_receipt"]["head"].clone();
        reopen(&mut s);
        let answer = ask(&mut s, "Le ruban est sur lequel ?");
        assert!(answer.contains("rouge") && !answer.contains("gris"));
        assert_eq!(s["world"]["references"]["selected"]["predecessor"], revised);
        let answer = ask(&mut s, "Et l’autre, il a quoi ?");
        assert!(answer.contains("gris") && answer.contains("sangle"));
        assert_eq!(
            s["world"]["references"]["selected"]["predecessor"],
            previous
        );
    }
}

#[test]
fn a_question_selects_nothing_until_a_contrast_is_named() {
    let mut s = start();
    ask(&mut s, "J’ai deux valises, une bleue et une jaune.");
    ask(
        &mut s,
        "La bleue a une étiquette et la jaune a une serrure.",
    );
    let question = ask(&mut s, "La valise a quoi ?");
    assert!(question.contains("bleue") && question.contains("jaune") && question.contains('?'));
    assert_eq!(
        s["world"]["references"]["domain"].as_array().unwrap().len(),
        2
    );
    assert!(s["world"]["references"]["selected"].is_null());
    ask(&mut s, "Merci !");
    reopen(&mut s);
    let response = ask(&mut s, "La seconde.");
    assert!(response.contains("serrure") && !response.contains("étiquette"));
}

#[test]
fn a_quoted_or_uncertain_edit_cannot_displace_a_direct_assignment() {
    let mut s = start();
    ask(
        &mut s,
        "J’ai trois vélos, un violet, un orange et un blanc.",
    );
    ask(
        &mut s,
        "Le premier a une sonnette, le deuxième un panier et le dernier un siège.",
    );
    assert_eq!(forms(&s).len(), 6);
    let revision = ask(&mut s, "Le blanc a finalement une caisse.");
    assert!(revision.contains("blanc") && revision.contains("caisse"));
    let current = s["turn_receipt"]["head"].clone();
    ask(&mut s, "Un vendeur m’a dit que le blanc a une poche.");
    ask(&mut s, "« Le blanc a un moteur ».");
    ask(&mut s, "Et si le blanc avait une lampe ?");
    reopen(&mut s);
    let answer = ask(&mut s, "Le blanc a quoi ?");
    assert!(answer.contains("caisse"));
    assert_eq!(s["world"]["references"]["selected"]["predecessor"], current);
    assert_eq!(forms(&s).len(), 3);
    assert!(ask(&mut s, "Et le violet ?").contains("sonnette"));
}

#[test]
fn ambiguous_replacement_waits_for_a_member_before_revising() {
    let mut s = start();
    ask(&mut s, "Je vois deux boîtes, une verte et une rouge.");
    ask(&mut s, "La verte a un ruban, la rouge un ruban.");
    let before = s["turn_receipt"]["head"].clone();
    let question = ask(&mut s, "En fait, c’est un fermoir à la place du ruban.");
    assert!(question.contains('?') && question.contains("verte") && question.contains("rouge"));
    assert_eq!(
        s["world"]["references"]["domain"].as_array().unwrap().len(),
        2
    );
    assert!(s["world"]["references"]["selected"].is_null());
    let request = s["turn_receipt"]["head"].clone();
    ask(&mut s, "Merci.");
    reopen(&mut s);
    let response = ask(&mut s, "La verte.");
    assert!(response.contains("verte") && response.contains("fermoir"));
    assert_eq!(s["world"]["references"]["selected"]["predecessor"], before);
    assert!(
        s["world"]["interpretation"]["conclusion"]["evidence"]
            .as_array()
            .unwrap()
            .contains(&request)
    );
    reopen(&mut s);
    let response = ask(&mut s, "La rouge, qu’est-ce qu’elle a ?");
    assert!(response.contains("ruban") && !response.contains("fermoir"));
}

#[test]
fn same_modifier_in_different_groups_does_not_transfer_evidence() {
    let mut s = start();
    ask(&mut s, "J’ai un sac bleu et un sac jaune.");
    let root = s["turn_receipt"]["head"].clone();
    ask(&mut s, "Le sac bleu a une poche.");
    ask(&mut s, "Je vois deux vélos, un bleu et un blanc.");
    ask(&mut s, "Le vélo bleu a une sonnette.");
    reopen(&mut s);
    let response = ask(&mut s, "Le sac bleu a quoi ?");
    assert!(response.contains("poche") && !response.contains("sonnette"));
    assert_eq!(s["world"]["references"]["selected"]["target"], root);
    let ask_more = ask(&mut s, "Et le bleu, il a quoi ?");
    assert!(
        ask_more.contains('?') && ask_more.contains("sac bleu") && ask_more.contains("vélo bleu")
    );
    assert!(s["world"]["references"]["selected"].is_null());
    let resolved = ask(&mut s, "Le vélo.");
    assert!(resolved.contains("sonnette") && !resolved.contains("poche"));
}

#[test]
fn the_second_answer_means_the_second_presented_candidate() {
    let mut s = start();
    ask(
        &mut s,
        "J’ai trois valises, une rouge, une grise et une bleue.",
    );
    ask(
        &mut s,
        "La rouge a un cadenas, la grise une poche et la bleue une poche.",
    );
    let question = ask(&mut s, "En fait, c’est un ruban à la place de la poche.");
    assert!(
        question.contains("grise") && question.contains("bleue") && !question.contains("rouge")
    );
    ask(&mut s, "Merci.");
    reopen(&mut s);
    let response = ask(&mut s, "La deuxième.");
    assert!(response.contains("bleue") && response.contains("ruban"));
    assert!(ask(&mut s, "Et la grise ?").contains("poche"));
}
