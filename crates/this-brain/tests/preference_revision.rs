//! Exercise the real transport, graph readback and replay admission.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}

fn step(s: &mut Value, t: &str) -> Value {
    let a=lab_turn(&json!({"op":"turn","records":s["records"],"require_graph":true,"actual_graph":s["graph"],"input_mode":"text","text":t,"allow_public_research":false})).unwrap();
    let old = s["records"].as_array().unwrap();
    assert_eq!(&a["records"].as_array().unwrap()[..old.len()], old);
    assert!(a["tool_request"].is_null() && a["avatar_request"].is_null());
    if a["act"].as_str().unwrap().starts_with("grounding_v5_") {
        assert!(
            a["turn_receipt"]["effects"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e["kind"] == "episode")
        );
    }
    *s = a.clone();
    a
}

fn contains(a: &Value, part: &str) {
    assert!(
        a["text"].as_str().unwrap().contains(part),
        "{} missing {part} in {}",
        a["act"],
        a["text"]
    );
}

#[test]
fn an_unbound_correction_survives_an_aside_and_forks_on_the_reply() {
    let mut s = start();
    let base = step(&mut s, "Inès prend du thé et Jade du café.");
    contains(&base, "Jade");
    let q = step(&mut s, "Finalement, elle préfère une infusion.");
    assert_eq!(q["act"], "grounding_v5_ask");
    let graph = &q["world"]["interpretation"];
    assert_eq!(graph["refinement"]["forms"].as_array().unwrap().len(), 2);
    assert_eq!(graph["conclusion"]["roles"]["role"], "actor");
    step(&mut s, "Merci !");
    let mut fork = lab_turn(&json!({"op":"inspect","records":s["records"]})).unwrap();
    let a = step(&mut s, "Jade.");
    contains(&a, "infusion");
    let b = step(&mut fork, "Inès.");
    contains(&b, "infusion");
    let current = step(&mut s, "Et pour Jade ?");
    contains(&current, "infusion");
    assert_eq!(
        current["world"]["interpretation"]["conclusion"]["evidence"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    contains(&step(&mut s, "Avant, Jade prenait quoi ?"), "café");
    contains(&step(&mut s, "Et Inès ?"), "thé");
    contains(&step(&mut fork, "Et Jade ?"), "café");
    contains(&step(&mut fork, "Qui prend une infusion ?"), "Inès");
}

#[test]
fn distributed_choices_keep_the_speaker_separate_from_a_third_party() {
    let mut s = start();
    step(
        &mut s,
        "Je prépare un goûter. Moi je prends une brioche, Lina une crêpe.",
    );
    step(&mut s, "En fait elle préfère un pain au chocolat.");
    let a = step(&mut s, "Je lui sers quoi ?");
    contains(&a, "Lina");
    contains(&a, "pain au chocolat");
    assert!(!a["text"].as_str().unwrap().contains("crêpe"));
    contains(&step(&mut s, "Et moi ?"), "brioche");
    assert_ne!(
        step(&mut s, "Et toi ?")["world"]["interpretation"]["conclusion"]["operation"],
        "mem_choice_recall"
    );
    assert_eq!(
        step(&mut s, "Qui prend la crêpe ?")["act"],
        "grounding_v5_reserve"
    );
    assert_eq!(
        step(&mut s, "Emma prend quoi ?")["act"],
        "grounding_v5_reserve"
    );
}

#[test]
fn a_pair_is_not_a_decision_until_selected() {
    let mut s = start();
    step(&mut s, "J’hésite entre le tango et la valse.");
    let unknown = step(&mut s, "J’ai choisi quoi ?");
    contains(&unknown, "hésitais");
    step(&mut s, "Merci, je réfléchis.");
    let selection = step(&mut s, "Allez, je choisis la seconde.");
    contains(&selection, "valse");
    let forms = selection["world"]["interpretation"]["refinement"]["forms"]
        .as_array()
        .unwrap();
    assert_eq!(forms.len(), 2);
    assert!(
        forms
            .iter()
            .any(|i| i["roles"]["incompatible"] == "different_option")
    );
    contains(&step(&mut s, "Et l’autre possibilité ?"), "tango");
    step(&mut s, "Bonne idée, merci.");
    contains(&step(&mut s, "Non, l’autre."), "tango");
    let r = step(&mut s, "Quel est mon choix ?");
    contains(&r, "tango");
    assert_eq!(
        r["world"]["interpretation"]["conclusion"]["evidence"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn speculation_and_quotation_do_not_assign_choices() {
    let mut s = start();
    step(&mut s, "Un sorbet pour Solène et une pêche pour Alexis.");
    for turn in [
        "Et si Solène prenait une pomme ?",
        "Alexis dit « Solène prend du chocolat ».",
        "Il paraît que Solène préfère un flan.",
        "Solène prend un gâteau ?",
        "Si Solène prend une fraise, Alexis aussi.",
    ] {
        step(&mut s, turn);
    }
    let a = step(&mut s, "Solène prend quoi ?");
    contains(&a, "sorbet");
    assert_eq!(
        a["world"]["interpretation"]["conclusion"]["evidence"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn an_unrelated_person_cannot_join_an_earlier_ambiguity() {
    let mut s = start();
    step(&mut s, "Camille préfère les pâtes et Joanna le riz.");
    assert_eq!(
        step(&mut s, "Elle prendra plutôt du boulgour.")["act"],
        "grounding_v5_ask"
    );
    step(&mut s, "Maya prend du quinoa.");
    let chosen = step(&mut s, "Je te parlais de Joanna.");
    contains(&chosen, "boulgour");
    let rows = chosen["world"]["interpretation"]["refinement"]["forms"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row["roles"]["actor"] == "Camille"
        && row["roles"]["incompatible"] == "different_participant"));
    contains(&step(&mut s, "Et Maya ?"), "quinoa");
    contains(&step(&mut s, "Et Camille ?"), "pâtes");
}

#[test]
fn replacing_a_shared_value_requires_a_participant() {
    let mut s = start();
    step(&mut s, "Pour moi, un café. Pour Daria, un café.");
    let a = step(&mut s, "À la place du café, une tisane.");
    assert_eq!(a["act"], "grounding_v5_ask");
    step(&mut s, "Mon téléphone vient de sonner.");
    contains(&step(&mut s, "Pour moi."), "tisane");
    contains(&step(&mut s, "Et Daria ?"), "café");
}

#[test]
fn a_new_assignment_invalidates_an_older_open_edit() {
    let mut s = start();
    step(&mut s, "Aline prend du thé et Sarah du lait.");
    step(&mut s, "Elle préfère du café.");
    step(&mut s, "Sarah prend une limonade.");
    let stale = step(&mut s, "Sarah.");
    assert_ne!(stale["act"], "grounding_v5_revise");
    contains(&step(&mut s, "Sarah prend quoi ?"), "limonade");
    contains(&step(&mut s, "Et Aline ?"), "thé");
}
