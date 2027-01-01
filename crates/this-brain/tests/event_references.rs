//! Public contract. Reconstruct the client from its journal on every turn.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}
fn step(s: &mut Value, text: &str) -> String {
    let r=lab_turn(&json!({"op":"turn","records":s["records"],"text":text,"input_mode":"text","actual_graph":s["graph"],"require_graph":true,"allow_public_research":false})).unwrap();
    let prefix = s["records"].as_array().unwrap();
    assert_eq!(prefix, &r["records"].as_array().unwrap()[..prefix.len()]);
    let msg = r["text"].as_str().unwrap().to_string();
    eprintln!("{text} -> {} {msg}", r["act"]);
    if r["act"].as_str().unwrap().starts_with("grounding_v6_") {
        assert_eq!(r["records"].as_array().unwrap().len(), prefix.len() + 1);
        assert!(r["tool_request"].is_null() && r["avatar_request"].is_null());
        let refs = &r["world"]["references"];
        assert_eq!(
            r["records"][prefix.len()]["body"]["reading"]["references"],
            *refs
        );
        for b in refs["domain"].as_array().unwrap() {
            for field in ["target", "predecessor"] {
                if let Some(id) = b[field].as_str() {
                    assert!(prefix.iter().any(|e| e["digest"] == id));
                }
            }
        }
        lab_turn(&json!({"op":"inspect","records":r["records"],"actual_graph":r["graph"],"require_graph":true})).unwrap();
    }
    *s = r;
    msg
}
fn expect(msg: String, yes: &[&str], no: &[&str]) {
    for x in yes {
        assert!(msg.contains(x), "Missing {x} in {msg}")
    }
    for x in no {
        assert!(!msg.contains(x), "Unexpected {x} in {msg}")
    }
}
fn head(s: &Value) -> String {
    s["records"].as_array().unwrap().last().unwrap()["digest"]
        .as_str()
        .unwrap()
        .to_owned()
}
fn compare(s: &Value, n: usize) {
    let proof = &s["world"]["interpretation"];
    let forms = proof["refinement"]["forms"].as_array().unwrap();
    assert_eq!(forms.len(), n);
    assert!(proof["selection"]["scales"].as_array().unwrap().len() >= 2);
    for f in forms {
        let ids = f["evidence"].as_array().unwrap();
        assert!(ids.contains(&f["roles"]["target"]));
    }
}
#[test]
fn phase_beats_recency_and_replacement_date() {
    for order in [[0, 1], [1, 0]] {
        let mut s = start();
        let mut roots = [String::new(), String::new()];
        for k in order {
            step(
                &mut s,
                ["Départ pour Rome mardi à 11 h.", "Retour vendredi soir."][k],
            );
            roots[k] = head(&s);
        }
        step(&mut s, "Merci !");
        step(&mut s, "Ah non, on part vendredi finalement.");
        compare(&s, 2);
        let first = head(&s);
        let selected = &s["world"]["references"]["selected"];
        assert_eq!(selected["target"], roots[0]);
        assert_eq!(selected["predecessor"], roots[0]);
        step(&mut s, "La radio dit « départ samedi ».");
        step(&mut s, "Finalement, nous partons mercredi.");
        compare(&s, 2);
        assert_eq!(s["world"]["references"]["selected"]["predecessor"], first);
        expect(
            step(&mut s, "Je rentre quand ?"),
            &["vendredi", "soir"],
            &["mercredi", "11 h"],
        );
        assert_eq!(s["world"]["references"]["selected"]["target"], roots[1]);
        expect(
            step(&mut s, "Et le départ, quel jour ?"),
            &["mercredi", "11 h"],
            &["mardi", "vendredi", "samedi"],
        );
        expect(
            step(&mut s, "Quel était le jour du départ initialement ?"),
            &["mardi"],
            &["mercredi"],
        );
    }
}
#[test]
fn ambiguity_is_not_a_license_to_edit() {
    let mut s = start();
    step(&mut s, "La séance est mardi à 10 h.");
    step(&mut s, "Mon cours est jeudi à 17 h.");
    let msg = step(&mut s, "Finalement à 18 h.");
    expect(msg, &["séance", "cours", "?"], &["18 h"]);
    compare(&s, 2);
    assert!(s["world"]["references"]["selected"].is_null());
    assert_eq!(
        s["world"]["references"]["domain"].as_array().unwrap().len(),
        2
    );
    let mut before = s.clone();
    expect(
        step(&mut before, "Quand est le cours ?"),
        &["17 h"],
        &["18 h"],
    );
    step(&mut s, "Bonjour !");
    step(&mut s, "Le cours.");
    expect(
        step(&mut s, "Quand est le cours ?"),
        &["18 h", "jeudi"],
        &["17 h"],
    );
    expect(
        step(&mut s, "Et la séance ?"),
        &["mardi", "10 h"],
        &["18 h"],
    );
}
#[test]
fn two_phases_in_one_span_are_distinct() {
    let mut s = start();
    step(&mut s, "Départ mardi et retour samedi.");
    let id = head(&s);
    step(&mut s, "Le retour est repoussé à dimanche.");
    compare(&s, 2);
    let key = s["world"]["references"]["selected"]["key"].clone();
    assert_eq!(s["world"]["references"]["selected"]["target"], id);
    expect(
        step(&mut s, "Quand est le départ ?"),
        &["mardi"],
        &["dimanche"],
    );
    assert_ne!(s["world"]["references"]["selected"]["key"], key);
    expect(
        step(&mut s, "Je rentre quand ?"),
        &["dimanche"],
        &["samedi"],
    );
}
#[test]
fn an_unknown_event_cannot_cancel_or_reschedule_a_known_one() {
    let mut s = start();
    step(&mut s, "Départ mardi.");
    step(&mut s, "Retour samedi.");
    for msg in [
        "Si on rentrait dimanche ?",
        "Le retour est-il vendredi ?",
        "Il a dit « on rentre lundi ».",
        "La visite est décalée à dimanche.",
    ] {
        step(&mut s, msg);
    }
    expect(
        step(&mut s, "Quand est le retour ?"),
        &["samedi"],
        &["dimanche", "vendredi", "lundi"],
    );
    expect(step(&mut s, "Et le départ ?"), &["mardi"], &["dimanche"]);
}
#[test]
fn actors_with_same_event_noun_and_twin_times() {
    let mut s = start();
    step(&mut s, "Rendez-vous avec Nour mardi à 10 h.");
    step(&mut s, "Rendez-vous avec Jules mercredi à 11 h.");
    step(&mut s, "Le rendez-vous avec Nour passe à 11 h.");
    compare(&s, 2);
    step(&mut s, "Finalement à 15 h.");
    assert_eq!(s["act"], "grounding_v6_ask");
    step(&mut s, "Celui avec Jules.");
    expect(
        step(&mut s, "Et avec Nour ?"),
        &["11 h", "mardi"],
        &["15 h"],
    );
    expect(
        step(&mut s, "Quelle heure avec Jules ?"),
        &["15 h", "mercredi"],
        &["11 h"],
    );
}

#[test]
fn an_unrelated_predicate_does_not_authorize_an_edit() {
    for aside in [
        "Finalement je vais chez le dentiste jeudi.",
        "Finalement je ne pars plus jeudi.",
        "C'est ma sœur qui revient jeudi.",
        "Je pense que je partirai jeudi.",
        "J'ai entendu dire que le départ était jeudi.",
        "Il semblerait que le départ soit reporté à jeudi.",
        "Apparemment le départ est reporté à mercredi.",
        "Finalement, je vais mercredi au cinéma.",
    ] {
        let mut s = start();
        step(&mut s, "Départ lundi.");
        step(&mut s, "Retour samedi.");
        step(&mut s, aside);
        expect(
            step(&mut s, "Je rentre quand ?"),
            &["samedi"],
            &["mercredi", "jeudi"],
        );
        expect(
            step(&mut s, "Quand est le départ ?"),
            &["lundi"],
            &["mercredi", "jeudi"],
        );
    }
}
#[test]
fn old_value_is_a_constraint_and_new_value_is_not() {
    let mut s = start();
    step(&mut s, "Départ mardi à 15 h.");
    step(&mut s, "Retour jeudi à 17 h.");
    step(&mut s, "Finalement jeudi au lieu de mardi.");
    compare(&s, 2);
    expect(
        step(&mut s, "Quand est le départ ?"),
        &["jeudi", "15 h"],
        &["17 h", "mardi"],
    );
    step(
        &mut s,
        "Le retour est décalé à vendredi au lieu de jeudi à 15 h.",
    );
    expect(
        step(&mut s, "Je rentre quand ?"),
        &["jeudi", "17 h"],
        &["vendredi", "15 h"],
    );
}
#[test]
fn two_people_sharing_one_episode_keep_their_own_slots() {
    let mut s = start();
    step(
        &mut s,
        "Rendez-vous avec Alice vendredi et rendez-vous avec Vincent lundi.",
    );
    step(&mut s, "Finalement à 13 h.");
    compare(&s, 2);
    step(&mut s, "Celui avec Vincent.");
    expect(
        step(&mut s, "Quand est le rendez-vous avec Alice ?"),
        &["vendredi"],
        &["lundi", "13 h"],
    );
    expect(
        step(&mut s, "Et avec Vincent ?"),
        &["lundi", "13 h"],
        &["vendredi"],
    );
}

#[test]
fn old_trip_separates_outbound_and_inbound() {
    let mut s = start();
    step(&mut s, "Pour mon séjour à Lille, départ mardi.");
    step(&mut s, "Retour vendredi soir.");
    step(&mut s, "Ah non, on part mercredi finalement.");
    compare(&s, 2);
    expect(
        step(&mut s, "Je rentre quand ?"),
        &["vendredi", "soir"],
        &["mercredi"],
    );
    expect(
        step(&mut s, "Et le départ, on a dit quel jour au final ?"),
        &["mercredi"],
        &["vendredi", "mardi"],
    );
}
#[test]
fn ordinal_is_bound_to_the_actual_question() {
    let mut s = start();
    step(&mut s, "Rendez-vous vendredi à 12 h au parc.");
    step(&mut s, "Rendez-vous lundi à 10 h au musée.");
    let first = head(&s);
    step(&mut s, "Rendez-vous jeudi à 16 h au musée.");
    expect(
        step(&mut s, "Quelle heure au musée ?"),
        &["10 h", "16 h", "?"],
        &["parc"],
    );
    assert_eq!(
        s["world"]["references"]["presented"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    expect(
        step(&mut s, "Le premier."),
        &["lundi", "10 h"],
        &["vendredi", "12 h"],
    );
    assert_eq!(s["world"]["references"]["selected"]["target"], first);
}
#[test]
fn withdrawn_edit_cannot_be_applied_later() {
    let mut s = start();
    step(&mut s, "Départ lundi.");
    step(&mut s, "Retour jeudi.");
    expect(step(&mut s, "Finalement samedi."), &["?"], &[]);
    step(&mut s, "Laisse tomber ce changement.");
    step(&mut s, "Le retour.");
    expect(step(&mut s, "Je rentre quand ?"), &["jeudi"], &["samedi"]);
}

#[test]
fn mention_clarification_uses_spoken_names_and_the_selected_focus() {
    let mut s = start();
    step(&mut s, "Salut !");
    step(&mut s, "Mon chat vient de rentrer.");
    let first = head(&s);
    step(&mut s, "Mon chien vient de sortir.");
    expect(
        step(&mut s, "Il est trempé."),
        &["chat", "chien", "?"],
        &[&first],
    );
    expect(step(&mut s, "Le chat."), &["chat"], &["chien", "?"]);
    assert_eq!(s["world"]["references"]["selected"]["target"], first);
    expect(
        step(&mut s, "Il est tranquille."),
        &["chat", "tranquille"],
        &["chien", "?"],
    );
}

#[test]
fn slot_transition_retrieves_the_original_clock_and_keeps_the_proposal_separate() {
    for cue in [
        "On passe de 10 h à 14 h.",
        "Finalement, pas 10 h mais 14 h.",
        "Finalement 14 h au lieu de 10 h.",
    ] {
        let mut s = start();
        step(&mut s, "Départ mardi à 10 h.");
        step(&mut s, "Retour jeudi à 14 h.");
        step(&mut s, cue);
        expect(
            step(&mut s, "Quand est le départ ?"),
            &["mardi", "14 h"],
            &["10 h"],
        );
        expect(
            step(&mut s, "Quand est le retour ?"),
            &["jeudi", "14 h"],
            &["mardi"],
        );
    }
    let mut s = start();
    step(&mut s, "Départ mardi matin.");
    step(&mut s, "Retour jeudi.");
    step(&mut s, "Finalement lundi soir au lieu de mardi matin.");
    expect(
        step(&mut s, "Quand est le départ ?"),
        &["lundi soir"],
        &["matin"],
    );
    expect(
        step(&mut s, "Finalement départ mercredi et retour dimanche."),
        &["?"],
        &[],
    );
    expect(
        step(&mut s, "Quand est le départ ?"),
        &["lundi soir"],
        &["mercredi"],
    );
}

#[test]
fn a_place_in_the_subject_is_a_locator_and_clock_boundaries_are_local() {
    let mut s = start();
    step(&mut s, "Départ lundi à 10 h.");
    step(&mut s, "Finalement jeudi je vais chez le dentiste.");
    expect(
        step(&mut s, "Quel jour est le départ ?"),
        &["lundi", "10 h"],
        &["jeudi", "dentiste"],
    );
    step(&mut s, "On passe de lundi à 10 h à mercredi à 15 h.");
    expect(
        step(&mut s, "Quel jour est le départ ?"),
        &["mercredi", "15 h"],
        &["10 h", "jeudi"],
    );
    for order in [[0, 1], [1, 0]] {
        let mut s = start();
        for k in order {
            step(
                &mut s,
                ["Rendez-vous lundi au parc.", "Rendez-vous jeudi au musée."][k],
            );
        }
        expect(
            step(&mut s, "Le rendez-vous au musée est reporté à mercredi."),
            &["mercredi", "musée"],
            &["parc", "?"],
        );
        compare(&s, 2);
        expect(
            step(&mut s, "Et au parc ?"),
            &["lundi"],
            &["mercredi", "musée"],
        );
    }
}
