//! End-to-end public contract, with a replay boundary after each turn.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

struct Session(Value);

impl Session {
    fn open() -> Self {
        Self(lab_turn(&json!({"op":"inspect","records":[]})).unwrap())
    }
    fn say(&mut self, text: &str) -> String {
        let prefix = &self.0["records"];
        let r = lab_turn(
            &json!({"op":"turn","records":prefix,"text":text,"input_mode":"text",
            "require_graph":true,"actual_graph":self.0["graph"],"allow_public_research":false}),
        )
        .unwrap();
        let reply = r["text"].as_str().unwrap().to_owned();
        eprintln!("{text} -> {} {reply}", r["act"]);
        let previous = prefix.as_array().unwrap();
        let records = r["records"].as_array().unwrap();
        assert_eq!(&records[..previous.len()], previous);
        if r["act"].as_str().unwrap().starts_with("grounding_v7_") {
            assert_eq!(r["world"]["schema"], "this-discourse/7");
            assert_eq!(records.len(), previous.len() + 1);
            let links = &r["world"]["references"];
            assert_eq!(links["version"], 2);
            assert_eq!(
                records.last().unwrap()["body"]["reading"]["references"],
                *links
            );
            assert!(r["tool_request"].is_null() && r["avatar_request"].is_null());
            for b in links["domain"].as_array().unwrap() {
                for name in ["target", "predecessor"] {
                    let id = b[name].as_str().unwrap();
                    assert!(previous.iter().any(|e| e["digest"] == id));
                }
            }
            lab_turn(&json!({"op":"inspect","records":records,"actual_graph":r["graph"],"require_graph":true})).unwrap();
        }
        self.0 = r;
        reply
    }
    fn id(&self) -> Value {
        self.0["records"].as_array().unwrap().last().unwrap()["digest"].clone()
    }
    fn check(&mut self, text: &str, yes: &[&str], no: &[&str]) {
        let reply = self.say(text);
        for term in yes {
            assert!(reply.contains(term), "{term} missing in {reply}")
        }
        for term in no {
            assert!(!reply.contains(term), "{term} unexpected in {reply}")
        }
    }
}

#[test]
fn detached_subject_and_clock_survive_permutation_and_a_side_story() {
    for reversed in [false, true] {
        let mut s = Session::open();
        let other = "Rendez-vous avec Louis jeudi à 16 h.";
        if reversed {
            s.say(other);
        }
        s.say("Rendez-vous avec Nina lundi à 10 h.");
        let nina = s.id();
        if !reversed {
            s.say(other);
        }
        let text =
            "Nina vient de m’appeler, ce sera à 16 h finalement. Pour Louis, rien ne change.";
        s.check(text, &["Nina", "16 h", "lundi"], &["Louis", "jeudi"]);
        let r = &s.0["world"]["references"];
        assert_eq!(r["selected"]["target"], nina);
        let source = &r["fragment"];
        assert_eq!(
            &text[source[0].as_u64().unwrap() as usize..source[1].as_u64().unwrap() as usize],
            "ce sera à 16 h finalement"
        );
        let trace = &s.0["world"]["interpretation"];
        assert_eq!(trace["refinement"]["forms"].as_array().unwrap().len(), 2);
        assert!(trace["selection"]["scales"].as_array().unwrap().len() >= 2);
        s.say("Merci !");
        s.check(
            "Et le rendez-vous avec Louis ?",
            &["jeudi", "16 h"],
            &["Nina"],
        );
        s.check(
            "Quand est le rendez-vous avec Nina ?",
            &["lundi", "16 h"],
            &["jeudi", "10 h"],
        );
    }
}

#[test]
fn suspend_only_the_value_not_the_aside() {
    let mut s = Session::open();
    s.say("Rendez-vous avec Clara mardi à 8 h.");
    let root = s.id();
    s.say("Rendez-vous avec Emma mercredi à 11 h.");
    s.check(
        "J’étais au cinéma, enfin bref, ce sera à 14 h finalement.",
        &["Clara", "Emma", "?"],
        &["cinéma"],
    );
    assert_eq!(
        s.0["world"]["references"]["domain"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(s.0["world"]["references"]["selected"].is_null());
    s.say("Merci !");
    s.check("Celui avec Clara.", &["mardi", "14 h"], &["cinéma", "Emma"]);
    assert_eq!(s.0["world"]["references"]["selected"]["target"], root);
    s.check(
        "Et celui avec Emma ?",
        &["mercredi", "11 h"],
        &["14 h", "cinéma"],
    );
    s.check(
        "Et celui avec Clara ?",
        &["mardi", "14 h"],
        &["8 h", "cinéma"],
    );
}

#[test]
fn unrelated_times_never_become_the_replacement() {
    for story in [
        "Je suis sortie du bureau à 18 h. Le départ est décalé à 7 h.",
        "Le départ est décalé à 7 h. Je suis sortie du bureau à 18 h.",
    ] {
        let mut s = Session::open();
        s.say("Départ lundi à 8 h et retour samedi à 17 h.");
        s.check(story, &["lundi", "7 h"], &["18 h", "samedi"]);
        s.check("Et le retour ?", &["samedi", "17 h"], &["18 h", "lundi"]);
        s.check(
            "Quand est le départ ?",
            &["lundi", "7 h"],
            &["18 h", "samedi"],
        );
    }
}

#[test]
fn do_not_authorize_an_edit_by_extracting_a_report() {
    for text in [
        "Il pense que le départ est décalé à jeudi.",
        "J’étais en retard. J’ai lu « finalement départ jeudi ».",
        "Si je partais finalement jeudi, ce serait mieux ?",
        "Ma cousine m’a dit que le départ serait jeudi.",
    ] {
        let mut s = Session::open();
        s.say("Départ lundi à 10 h.");
        s.say(text);
        assert_ne!(s.0["act"], "grounding_v7_revise");
        s.check("Quand est le départ ?", &["lundi", "10 h"], &["jeudi"]);
    }
}

#[test]
fn current_previous_and_stale_clock_are_distinct() {
    let mut s = Session::open();
    s.say("Le match est jeudi à 9 h.");
    s.check(
        "J’ai retrouvé le billet, le match passe de jeudi à 9 h à lundi à 14 h.",
        &["lundi", "14 h"],
        &["9 h"],
    );
    s.say("Une autre feuille ! Le match passe de jeudi à 9 h à mardi à 12 h.");
    assert!(s.0["world"]["references"]["selected"].is_null());
    s.check(
        "Quand est le match maintenant ?",
        &["lundi", "14 h"],
        &["mardi", "12 h"],
    );
    s.check("Et à l’origine ?", &["jeudi", "9 h"], &["lundi"]);
}

#[test]
fn separated_actors_do_not_swap_duties_after_a_story() {
    let mut s = Session::open();
    s.say("Camille apporte le pain et Noémie le gâteau.");
    let root = s.id();
    s.check(
        "J’ai vu Noémie au marché. Finalement Camille apporte les boissons.",
        &["Camille", "boissons"],
        &["Noémie", "marché"],
    );
    assert_eq!(s.0["world"]["references"]["selected"]["target"], root);
    assert_eq!(
        s.0["world"]["interpretation"]["refinement"]["forms"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    s.check(
        "Qui apporte le gâteau ?",
        &["Noémie", "gâteau"],
        &["boissons"],
    );
    s.check(
        "Qu’apporte Camille maintenant ?",
        &["Camille", "boissons"],
        &["pain"],
    );
    s.check(
        "Et Camille, elle apporte quoi avant la correction ?",
        &["Camille", "pain"],
        &["boissons"],
    );
}

#[test]
fn a_new_place_in_a_side_story_does_not_replace_the_venue() {
    let mut s = Session::open();
    s.say("La séance est prévue au musée mardi à 14 h.");
    s.check(
        "On était au parc, et finalement la séance est reportée à mercredi à 9 h.",
        &["mercredi", "musée", "9 h"],
        &["parc"],
    );
    s.check("Où aura lieu la séance ?", &["musée"], &["parc"]);
}

#[test]
fn an_unresolved_fragment_can_be_bound_after_a_digression() {
    let mut s = Session::open();
    s.say("Départ mardi à 8 h et retour samedi à 17 h.");
    s.say("Je suis dans le train. Finalement ce sera à 13 h.");
    s.say("Merci, je cherche mes lunettes.");
    s.check(
        "Je parlais du retour.",
        &["samedi", "13 h"],
        &["train", "mardi"],
    );
    s.check(
        "À quelle heure est le départ ?",
        &["mardi", "8 h"],
        &["samedi", "13 h"],
    );
    s.check("Et le retour ?", &["samedi", "13 h"], &["mardi", "8 h"]);
}

#[test]
fn an_adjacent_day_and_a_relative_day_have_distinct_sources() {
    let mut s = Session::open();
    s.say("Mercredi à 8 h, j’ai mon contrôle chez la dentiste.");
    s.say("Je vois le kiné à 14 h ce jour-là.");
    s.check(
        "Le kiné vient de m’écrire, ce sera à 10 h finalement.",
        &["10 h", "kiné", "mercredi"],
        &["dentiste"],
    );
    s.check(
        "Redonne-moi les deux horaires.",
        &["dentiste", "8 h", "10 h", "kiné"],
        &["14 h"],
    );
}

#[test]
fn an_unmatched_explicit_address_and_a_withdrawal_block_fallback_writes() {
    for text in [
        "Pour Bérénice, ce sera à 20 h finalement.",
        "Max vient de m’appeler. Concernant le concert, ce sera à 20 h finalement.",
        "Je doute que le rendez-vous soit finalement à 20 h.",
        "Je relis son message. Le rendez-vous est décalé à 20 h.",
        "Le rendez-vous est reporté à 20 h. Ne change rien.",
    ] {
        let mut s = Session::open();
        s.say("Rendez-vous avec Max mardi à 7 h.");
        s.say(text);
        assert!(s.0["world"]["references"]["selected"].is_null());
        s.check("Quand est le rendez-vous avec Max ?", &["7 h"], &["20 h"]);
    }
}

#[test]
fn a_transfer_retains_other_roles_and_identifies_the_old_actor() {
    let mut s = Session::open();
    s.say("Adèle apporte la nappe et Jérôme les serviettes.");
    s.say("J’ai eu de ses nouvelles. Adèle apporte les serviettes à la place de Jérôme.");
    s.check(
        "Qui apporte quoi ?",
        &["Adèle", "serviettes", "nappe"],
        &["Jérôme"],
    );
    s.check(
        "Qui apportait les serviettes avant la correction ?",
        &["Jérôme"],
        &["Adèle"],
    );
}

#[test]
fn a_correction_in_an_unrelated_clause_cannot_replace_the_carried_object() {
    let mut s = Session::open();
    s.say("Sarah apporte la lampe et Julie les piles.");
    s.say("Sarah apporte une tente. Correction, le train part à 19 h.");
    s.check(
        "Qui apporte quoi ?",
        &["Sarah", "lampe", "Julie", "piles"],
        &["tente"],
    );
    s.say("Pour Julie, je viens de trouver une idée. C’est le restaurant finalement.");
    s.check(
        "Qui apporte quoi ?",
        &["Sarah", "lampe", "Julie", "piles"],
        &["restaurant"],
    );
}

#[test]
fn two_independent_positive_edits_never_collapse_into_one() {
    let mut s = Session::open();
    s.say("Départ lundi à 8 h et retour samedi à 17 h.");
    s.check(
        "Le départ passe à 12 h. Le retour est reporté à 19 h.",
        &["?"],
        &[],
    );
    assert!(s.0["world"]["references"]["selected"].is_null());
    s.check("Quand est le retour ?", &["17 h"], &["19 h"]);
    s.check("Et le départ ?", &["8 h"], &["12 h"]);
}

#[test]
fn an_aside_is_not_in_the_edited_personal_choice() {
    let mut s = Session::open();
    s.say("Une citronnade pour Abel.");
    s.say("Je prends un thé.");
    let root = s.id();
    s.check(
        "J’ai croisé Abel ce matin. Finalement je prends un café.",
        &["café"],
        &["Abel", "matin"],
    );
    assert_eq!(s.0["world"]["references"]["selected"]["target"], root);
    s.check("Quelle est la boisson d’Abel ?", &["citronnade"], &["café"]);
    s.check("Et la mienne ?", &["café"], &["citronnade"]);
}
