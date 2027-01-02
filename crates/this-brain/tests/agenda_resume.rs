//! Rebuild every response from the verified speaker journal.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}

fn step(state: &mut Value, text: &str) -> String {
    let next=lab_turn(&json!({"op":"turn","records":state["records"],"require_graph":true,
        "actual_graph":state["graph"],"input_mode":"text","text":text,"allow_public_research":false})).unwrap();
    let prefix = state["records"].as_array().unwrap();
    assert_eq!(&next["records"].as_array().unwrap()[..prefix.len()], prefix);
    assert!(next["tool_request"].is_null() && next["avatar_request"].is_null());
    let reply = next["text"].as_str().unwrap().to_owned();
    eprintln!("{text} => {} {reply}", next["act"]);
    *state = next;
    reply
}
fn expect(text: &str, yes: &[&str], no: &[&str]) {
    for x in yes {
        assert!(text.contains(x), "{text} should contain {x}")
    }
    for x in no {
        assert!(!text.contains(x), "{text} should omit {x}")
    }
}
#[test]
fn location_revision_preserves_time_and_participant_after_an_aside() {
    let mut s = start();
    step(
        &mut s,
        "On se retrouve avec Lou mardi à midi devant le théâtre.",
    );
    step(&mut s, "J’ai laissé mon parapluie dans la voiture.");
    step(&mut s, "Changement de lieu, ce sera au parc. Même heure.");
    expect(
        &step(&mut s, "C’était où au départ ?"),
        &["théâtre"],
        &["parc", "voiture"],
    );
    expect(
        &step(&mut s, "Et au final, où et quand ?"),
        &["parc", "mardi", "12 h 00", "Lou"],
        &["théâtre", "voiture"],
    );
    assert_eq!(
        s["world"]["interpretation"]["conclusion"]["evidence"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}
#[test]
fn edit_waits_for_its_subject_and_does_not_replace_the_other_event() {
    let mut s = start();
    step(&mut s, "J’ai rendez-vous avec Nina lundi à 14 h.");
    step(&mut s, "J’ai rendez-vous avec Léon jeudi à 17 h.");
    let q = step(&mut s, "Finalement à 18 h.");
    expect(&q, &["Nina", "Léon", "?"], &[]);
    assert_eq!(s["world"]["interpretation"]["conclusion"]["mode"], "ask");
    step(&mut s, "Mon chat fait la sieste.");
    let mut fork = s.clone();
    expect(
        &step(&mut s, "Celui avec Nina."),
        &["Nina", "18 h 00", "lundi"],
        &["Léon", "14 h 00"],
    );
    expect(
        &step(&mut fork, "Celui avec Léon."),
        &["Léon", "18 h 00", "jeudi"],
        &["Nina", "17 h 00"],
    );
    expect(
        &step(&mut s, "Quelle heure avec Léon ?"),
        &["17 h 00"],
        &["18 h 00"],
    );
    expect(&step(&mut s, "Et avec Nina ?"), &["18 h 00"], &["17 h 00"]);
}
#[test]
fn a_named_correction_can_bypass_a_more_recent_event() {
    let mut s = start();
    step(&mut s, "Le concert est vendredi à 20 h au théâtre.");
    step(&mut s, "La réunion est mardi à 15 h au bureau.");
    step(&mut s, "Le concert est décalé à samedi.");
    expect(
        &step(&mut s, "Quand a lieu le concert ?"),
        &["samedi", "20 h 00", "théâtre"],
        &["vendredi", "bureau", "15 h"],
    );
    expect(
        &step(&mut s, "Et la réunion ?"),
        &["mardi", "15 h 00", "bureau"],
        &["samedi", "20 h"],
    );
}
#[test]
fn a_proposed_or_quoted_change_is_never_an_update() {
    let mut s = start();
    step(&mut s, "Mon rendez-vous avec Jo est jeudi à 11 h au musée.");
    step(&mut s, "Finalement à 13 h ?");
    step(&mut s, "Si on décalait à 14 h, ça irait mieux.");
    step(&mut s, "Il a dit « finalement mercredi à 15 h ».");
    expect(
        &step(&mut s, "Où et quand est mon rendez-vous ?"),
        &["jeudi", "11 h 00", "musée"],
        &["mercredi", "15 h", "14 h", "13 h"],
    );
}
#[test]
fn alternatives_are_open_until_selected() {
    let mut s = start();
    step(&mut s, "Le cours est mardi ou jeudi.");
    expect(
        &step(&mut s, "Quel jour est le cours ?"),
        &["mardi", "jeudi", "?"],
        &[],
    );
    step(&mut s, "Finalement jeudi.");
    expect(
        &step(&mut s, "Quel jour est le cours ?"),
        &["jeudi"],
        &["mardi"],
    );
}

#[test]
fn the_clarification_itself_can_be_corrected_after_an_aside() {
    let mut s = start();
    step(&mut s, "J’ai rendez-vous avec Nina lundi à 14 h.");
    step(&mut s, "J’ai rendez-vous avec Léon jeudi à 17 h.");
    step(&mut s, "Finalement à 18 h.");
    step(&mut s, "Celui avec Nina.");
    step(&mut s, "Il pleut.");
    expect(
        &step(&mut s, "Non, je voulais dire Léon."),
        &["Léon", "18 h 00"],
        &["Nina"],
    );
    expect(
        &step(&mut s, "Quelle heure avec Nina ?"),
        &["14 h 00"],
        &["18 h 00", "17 h 00"],
    );
}
#[test]
fn relative_dates_share_their_evidence_without_merging_their_roles() {
    let mut s = start();
    step(&mut s, "Dimanche c’est brocante. La veille, pique-nique.");
    expect(
        &step(&mut s, "Samedi, quoi déjà ?"),
        &["samedi", "Pique-nique"],
        &["brocante"],
    );
    expect(
        &step(&mut s, "Et dimanche ?"),
        &["dimanche", "Brocante"],
        &["pique-nique"],
    );
}
#[test]
fn unanswered_slot_is_not_supplied_from_the_aside() {
    let mut s = start();
    step(&mut s, "Je retrouve Zoé le mercredi.");
    step(&mut s, "Mon chat dort sur le canapé.");
    let answer = step(&mut s, "Où est le rendez-vous ?");
    assert_eq!(
        s["world"]["interpretation"]["conclusion"]["mode"],
        "abstain"
    );
    expect(&answer, &["lieu"], &["canapé"]);
}
#[test]
fn closing_words_are_not_locations() {
    let mut s = start();
    step(&mut s, "Salut !");
    step(&mut s, "Mon bus arrive, à bientôt !");
    assert_ne!(
        s["world"]["interpretation"]["conclusion"]["operation"],
        "task_agenda"
    );
}
#[test]
fn a_new_slot_does_not_close_an_unrelated_choice() {
    let mut s = start();
    step(&mut s, "Le concert est mardi ou mercredi.");
    step(&mut s, "À 21 h.");
    expect(
        &step(&mut s, "Quel jour est le concert ?"),
        &["mardi", "mercredi", "21 h", "?"],
        &[],
    );
    step(&mut s, "La deuxième.");
    expect(
        &step(&mut s, "Quand est le concert ?"),
        &["mercredi", "21 h"],
        &["mardi"],
    );
}
#[test]
fn cancellation_retains_its_target_and_a_prior_version() {
    let mut s = start();
    step(&mut s, "Rendez-vous avec Maya mardi à 12 h.");
    step(&mut s, "Rendez-vous avec Elsa jeudi à 17 h.");
    step(&mut s, "Le rendez-vous avec Maya est annulé.");
    expect(
        &step(&mut s, "Quelle heure avec Maya ?"),
        &["annulation"],
        &["17 h", "12 h"],
    );
    expect(&step(&mut s, "Et avant ?"), &["12 h", "Maya"], &["17 h"]);
    expect(&step(&mut s, "Et avec Elsa ?"), &["17 h"], &["12 h"]);
}
#[test]
fn an_invitation_does_not_confirm_attendance() {
    let mut s = start();
    step(
        &mut s,
        "Pour la fête de jeudi, j’attends les réponses de Léa et de Nora.",
    );
    let q = step(&mut s, "Elle vient ?");
    expect(&q, &["Léa", "Nora", "?"], &[]);
    expect(
        &step(&mut s, "Je parle de Léa, elle vient ?"),
        &["pas de confirmation", "Léa"],
        &[],
    );
    step(&mut s, "Léa confirme sa présence.");
    expect(&step(&mut s, "Qui relancer ?"), &["Nora"], &["Léa"]);
    expect(
        &step(&mut s, "Rédige une question à lui poser avec son prénom."),
        &["Nora", "?"],
        &["Léa", "son prénom"],
    );
}

fn open_revision() -> Value {
    let mut s = start();
    step(&mut s, "J’ai rendez-vous avec Nina lundi à 14 h.");
    step(&mut s, "J’ai rendez-vous avec Léon jeudi à 17 h.");
    step(&mut s, "Finalement à 18 h.");
    s
}
#[test]
fn a_mention_is_not_permission_to_bind_the_edit() {
    let s = open_revision();
    for aside in ["Pas Nina.", "Nina ?", "Nina va bien."] {
        let mut branch = s.clone();
        step(&mut branch, aside);
        expect(
            &step(&mut branch, "Quelle heure avec Nina ?"),
            &["14 h 00"],
            &["18 h 00"],
        );
        expect(
            &step(&mut branch, "Quelle heure avec Léon ?"),
            &["17 h 00"],
            &["18 h 00"],
        );
    }
}
#[test]
fn a_later_revision_invalidates_the_pending_edit_for_that_subject() {
    let mut s = open_revision();
    step(&mut s, "Le rendez-vous avec Nina est décalé à 16 h.");
    step(&mut s, "Celui avec Nina.");
    expect(
        &step(&mut s, "Quelle heure avec Nina ?"),
        &["16 h 00"],
        &["18 h 00", "14 h 00"],
    );
}
#[test]
fn cancelling_an_unknown_appointment_does_not_cancel_a_known_one() {
    let mut s = start();
    step(&mut s, "J’ai rendez-vous avec Nina lundi à 14 h.");
    step(&mut s, "Le rendez-vous avec Léon est annulé.");
    expect(
        &step(&mut s, "Quelle heure avec Nina ?"),
        &["14 h 00"],
        &["annulation", "Léon"],
    );
}
#[test]
fn an_unrelated_visit_is_not_an_rsvp_and_a_named_recipient_wins() {
    let mut s = start();
    step(
        &mut s,
        "Pour la fête de jeudi, j’attends les réponses de Léa et de Nora.",
    );
    step(&mut s, "Léa vient au bureau vendredi.");
    expect(&step(&mut s, "Qui relancer ?"), &["Léa", "Nora"], &[]);
    step(&mut s, "Léa confirme sa présence.");
    expect(
        &step(
            &mut s,
            "Rédige une question pour Léa pour confirmer sa présence.",
        ),
        &["Léa", "?"],
        &["Nora"],
    );
}
