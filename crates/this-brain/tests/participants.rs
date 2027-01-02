//! Public-ABI checks of participant-level edits, including replay.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn inspect(records: &Value) -> Value {
    lab_turn(&json!({"op":"inspect","records":records})).unwrap()
}

fn step(s: &mut Value, input: &str) -> String {
    let out=lab_turn(&json!({"op":"turn","records":s["records"],"require_graph":true,"actual_graph":s["graph"],"input_mode":"text","text":input,"allow_public_research":false})).unwrap();
    let prefix = s["records"].as_array().unwrap();
    assert_eq!(&out["records"].as_array().unwrap()[..prefix.len()], prefix);
    assert!(out["tool_request"].is_null() && out["avatar_request"].is_null());
    if out["act"].as_str().unwrap().starts_with("grounding_v6_") {
        assert_eq!(out["records"].as_array().unwrap().len(), prefix.len() + 1);
        assert_eq!(out["records"][prefix.len()]["body"]["kind"], "episode");
    }
    let text = out["text"].as_str().unwrap().to_string();
    *s = out;
    text
}

fn witness(s: &Value) -> String {
    s["records"].as_array().unwrap().last().unwrap()["digest"]
        .as_str()
        .unwrap()
        .into()
}

#[test]
fn possessive_revises_the_speaker_in_either_order() {
    for first in [false, true] {
        let mut s = inspect(&json!([]));
        if !first {
            step(&mut s, "Une citronnade pour Romane.");
        }
        step(&mut s, "Je prends un thé.");
        let origin = witness(&s);
        if first {
            step(&mut s, "Pour Romane, une citronnade.");
        }
        let answer = step(
            &mut s,
            "Merci, je change la mienne, je vais prendre un chocolat.",
        );
        assert!(answer.contains("chocolat"), "{answer}");
        let update = witness(&s);
        let trace = &s["world"]["interpretation"];
        assert_eq!(trace["refinement"]["forms"].as_array().unwrap().len(), 2);
        assert_eq!(s["world"]["references"]["selected"]["target"], origin);
        assert_eq!(s["world"]["references"]["selected"]["predecessor"], origin);
        step(&mut s, "Tu es là ?");
        s = inspect(&s["records"]);
        let unchanged = step(&mut s, "Quelle est la boisson de Romane ?");
        assert!(
            unchanged.contains("citronnade") && !unchanged.contains("chocolat"),
            "{unchanged}"
        );
        assert!(step(&mut s, "Et la mienne ?").contains("chocolat"));
        assert_eq!(s["world"]["references"]["selected"]["predecessor"], update);
        assert!(step(&mut s, "Je remplace la mienne par une tisane.").contains("tisane"));
        assert_eq!(s["world"]["references"]["selected"]["predecessor"], update);
        assert_eq!(s["world"]["references"]["selected"]["target"], origin);
        assert!(step(&mut s, "Et mon choix avant ?").contains("chocolat"));
        let all = step(&mut s, "Rappelle-moi les deux choix.");
        assert!(
            all.contains("citronnade") && all.contains("tisane") && !all.contains("chocolat"),
            "{all}"
        );
    }
}

#[test]
fn recipients_sharing_the_same_episode_remain_distinguishable() {
    let mut s = inspect(&json!([]));
    step(&mut s, "Léna prend du riz et Camille des frites.");
    let answer = step(&mut s, "Je remplace la sienne par un gratin.");
    assert!(
        answer.contains("Léna") && answer.contains("Camille") && answer.contains('?'),
        "{answer}"
    );
    let domain = s["world"]["references"]["domain"].as_array().unwrap();
    assert_eq!(domain.len(), 2);
    assert_eq!(domain[0]["target"], domain[1]["target"]);
    assert_ne!(domain[0]["key"], domain[1]["key"]);
    assert!(s["world"]["references"]["selected"].is_null());
    step(&mut s, "Merci.");
    s = inspect(&s["records"]);
    let mut fork = s.clone();
    assert!(step(&mut s, "Pour Léna.").contains("gratin"));
    assert!(step(&mut s, "Et Camille ?").contains("frites"));
    assert!(step(&mut fork, "Camille.").contains("gratin"));
    assert!(step(&mut fork, "Et Léna ?").contains("riz"));
}

#[test]
fn context_is_not_consent_to_allocate_a_replacement() {
    let mut s = inspect(&json!([]));
    step(&mut s, "Moi je prends une brioche, Julia une crêpe.");
    step(&mut s, "Je change la mienne, je vais prendre une pomme.");
    for aside in [
        "Et si je changeais la mienne pour du pain ?",
        "Ma voisine a dit « je change la mienne pour du pain ».",
        "On m’a dit que Julia prendra du pain.",
        "Je ne change pas la mienne pour du pain.",
        "Je remplace la mienne par du pain ?",
    ] {
        step(&mut s, aside);
        assert_ne!(s["act"], "grounding_v6_revise", "{aside}");
    }
    let result = step(&mut s, "Et la mienne ?");
    assert!(!result.contains("pain"), "{result}");
    assert!(step(&mut s, "Et la commande de Julia ?").contains("crêpe"));
}

#[test]
fn explicit_family_roles_compete_without_sharing_name_or_description() {
    let mut s = inspect(&json!([]));
    step(&mut s, "Mon cousin Antoine est pâtissier.");
    let root = witness(&s);
    step(&mut s, "Ma tante Solange, elle, est libraire.");
    step(&mut s, "Au fait, bonjour !");
    let cousin = step(&mut s, "Comment s’appelle mon cousin ?");
    assert!(
        cousin.contains("Antoine") && !cousin.contains("Solange"),
        "{cousin}"
    );
    assert_eq!(s["world"]["references"]["selected"]["target"], root);
    assert_eq!(
        s["world"]["interpretation"]["refinement"]["forms"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let aunt = step(&mut s, "Quel est le prénom de ma tante et son métier ?");
    assert!(
        aunt.contains("Solange") && aunt.contains("libraire") && !aunt.contains("Antoine"),
        "{aunt}"
    );
    step(&mut s, "En fait, mon cousin s’appelle Antonin.");
    assert_eq!(s["world"]["references"]["selected"]["target"], root);
    s = inspect(&s["records"]);
    let after = step(
        &mut s,
        "Rappelle-moi le prénom de mon cousin et son métier.",
    );
    assert!(
        after.contains("Antonin") && !after.contains("pâtissier"),
        "{after}"
    );
    assert!(step(&mut s, "Et le prénom de ma tante ?").contains("Solange"));
}

#[test]
fn multiple_people_can_have_the_same_role() {
    let mut s = inspect(&json!([]));
    step(&mut s, "Mon collègue Louis est comptable.");
    step(&mut s, "Mon collègue Jules arrive demain.");
    let result = step(&mut s, "Qui est mon collègue ?");
    assert!(
        result.contains("Louis") && result.contains("Jules") && result.contains('?'),
        "{result}"
    );
    assert!(s["world"]["references"]["selected"].is_null());
    assert_eq!(
        s["world"]["references"]["domain"].as_array().unwrap().len(),
        2
    );
}

#[test]
fn an_unrelated_future_action_does_not_change_an_order() {
    let mut s = inspect(&json!([]));
    step(&mut s, "Une limonade pour Lou et une infusion pour moi.");
    step(&mut s, "Je vais prendre le train.");
    assert_ne!(s["act"], "grounding_v6_revise");
    let own = step(&mut s, "Et mon choix ?");
    assert!(own.contains("infusion") && !own.contains("train"), "{own}");
}

#[test]
fn answering_an_ambiguous_read_does_not_edit_a_choice() {
    let mut s = inspect(&json!([]));
    step(&mut s, "Un flan pour Elise et un yaourt pour moi.");
    step(&mut s, "Je remplace le mien par du pain.");
    step(&mut s, "Pour Fatou, une orange.");
    let question = step(&mut s, "Et la sienne ?");
    assert!(
        question.contains("Elise") && question.contains("Fatou") && question.contains('?'),
        "{question}"
    );
    let root = witness(&s);
    step(&mut s, "Merci, je réfléchis.");
    s = inspect(&s["records"]);
    let reading = step(&mut s, "Pour Elise.");
    assert!(
        reading.contains("flan") && !reading.contains("orange"),
        "{reading}"
    );
    assert_eq!(s["act"], "grounding_v6_recall");
    assert!(
        s["world"]["interpretation"]["conclusion"]["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == &root)
    );
    assert!(step(&mut s, "Et la mienne ?").contains("pain"));
}
