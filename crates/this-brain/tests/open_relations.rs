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
        if r["act"].as_str().unwrap().starts_with("grounding_v8_") {
            assert_eq!(r["world"]["schema"], "this-discourse/8");
            assert_eq!(records.len(), previous.len() + 1);
            let links = &r["world"]["references"];
            assert_eq!(links["version"], 1);
            assert_eq!(
                records.last().unwrap()["body"]["reading"]["references"],
                *links
            );
            assert!(r["tool_request"].is_null() && r["avatar_request"].is_null());
            for b in links["domain"].as_array().unwrap() {
                let id = b["target"].as_str().unwrap();
                assert!(previous.iter().any(|e| e["digest"] == id));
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
fn keep_the_argument_while_disambiguating_an_untyped_object() {
    let mut s = Session::open();
    s.say("La lanterne est bleue et la nappe est verte.");
    let root = s.id();
    s.check(
        "Je sors du bus, finalement ce sera orange.",
        &["lanterne", "nappe", "?"],
        &["bus"],
    );
    let pending = s.id();
    let w = &s.0["world"];
    assert_eq!(w["references"]["presented"].as_array().unwrap().len(), 2);
    assert_eq!(w["projection"]["pending"]["value"], "orange");
    s.say("Merci beaucoup.");
    s.check("La nappe.", &["orange"], &["bus", "lanterne"]);
    let proof = &s.0["world"];
    assert_eq!(proof["references"]["selected"]["target"], root);
    assert_eq!(proof["projection"]["edges"][0]["source"], pending);
    s.check(
        "Et la lanterne, de quelle couleur ?",
        &["bleue"],
        &["orange"],
    );
    s.check(
        "Avant, de quelle couleur était la nappe ?",
        &["verte"],
        &["orange"],
    );
}
#[test]
fn replacement_can_identify_its_subject_by_prior_value() {
    for first in [
        "Le tablier est rouge et le bonnet est noir.",
        "Le bonnet est noir et le tablier est rouge.",
    ] {
        let mut s = Session::open();
        s.say(first);
        s.check(
            "J’ai retrouvé mes clefs. Je remplace le rouge par le jaune.",
            &["jaune", "tablier"],
            &["bonnet"],
        );
        s.check("Et le bonnet ?", &["noir"], &["jaune"]);
        s.check("Le tablier est de quelle couleur ?", &["jaune"], &["rouge"]);
    }
}
#[test]
fn state_is_derived_from_authorized_sources_only() {
    let mut s = Session::open();
    s.check(
        "J’ai rangé la boussole sous le coussin.",
        &["sous le coussin"],
        &[],
    );
    for raw in [
        "Il dit que la boussole est chez Ada.",
        "Si la boussole est chez Anna, on la retrouvera.",
        "« La boussole est dans le placard. »",
    ] {
        s.say(raw);
        assert!(s.0["world"]["projection"]["edges"].is_null());
    }
    s.check(
        "Où est la boussole ?",
        &["coussin"],
        &["Ada", "Anna", "placard"],
    );
    s.check(
        "La boussole est dans le tiroir. Son message disait « sous le tapis ». ",
        &["tiroir"],
        &["tapis"],
    );
    s.check("Où est la boussole ?", &["tiroir"], &["tapis", "coussin"]);
}
#[test]
fn scaled_quantity_and_other_slots_survive_an_aside() {
    let mut s = Session::open();
    s.say("Je commande six cartes et vingt timbres.");
    s.say("Le café a fermé, on double les cartes finalement.");
    s.check(
        "Combien en tout ?",
        &["12 cartes", "20 timbres", "32"],
        &["40"],
    );
    s.check("Et les cartes avant ?", &["6 cartes"], &["12"]);
}
#[test]
fn labels_need_no_task_specific_ontology() {
    let mut s = Session::open();
    s.check(
        "Zone azur : Mona. Zone ocre : Hakim.",
        &["Mona", "Hakim"],
        &[],
    );
    s.check(
        "Finalement, je remplace Hakim par Leïla.",
        &["Leïla", "ocre"],
        &["azur"],
    );
    s.check("Qui pour la zone azur ?", &["Mona"], &["Leïla"]);
    s.check("Et pour la zone ocre ?", &["Leïla"], &["Hakim"]);
}
#[test]
fn current_answer_and_original_history_are_distinct() {
    let mut s = Session::open();
    s.say("Romy gère les inscriptions.");
    s.say("J’ai changé de train. Yasmin gère les inscriptions.");
    s.check("Qui gère les inscriptions ?", &["Yasmin"], &["Romy"]);
    s.check(
        "Qui gérait les inscriptions avant ?",
        &["Romy"],
        &["Yasmin"],
    );
}

#[test]
fn simultaneous_patches_require_consistent_versions() {
    let mut s = Session::open();
    s.say("La lanterne est bleue et la nappe est verte.");
    s.check(
        "Finalement, pour la nappe, orange. Pour la lanterne, jaune.",
        &["orange", "jaune"],
        &["bleue", "verte"],
    );
    let proof = &s.0["world"];
    assert_eq!(
        proof["interpretation"]["refinement"]["forms"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let links = &proof["projection"]["edges"];
    assert_eq!(links.as_array().unwrap().len(), 2);
    assert_ne!(links[0]["replaces"]["key"], links[1]["replaces"]["key"]);
    s.check("Et la nappe ?", &["orange"], &["jaune"]);
    s.check(
        "Avant, de quelle couleur était la lanterne ?",
        &["bleue"],
        &["jaune"],
    );
    s.check("Finalement, rose, vert.", &["?"], &[]);
    assert_eq!(s.0["act"], "grounding_v8_ask");
    s.check("Et la nappe ?", &["orange"], &["vert", "rose"]);
}

#[test]
fn the_story_does_not_authorize_a_binding() {
    let mut s = Session::open();
    s.say("La veste est rouge et la cape est jaune.");
    s.check(
        "La cape est sale. Finalement bleu.",
        &["cape", "veste", "?"],
        &[],
    );
    s.say("Je retire la correction.");
    s.say("La cape.");
    s.check("De quelle couleur est la cape ?", &["jaune"], &["bleu"]);
}

#[test]
fn a_denial_has_no_invented_replacement() {
    let mut s = Session::open();
    s.say("La veste est rouge et la cape est jaune.");
    s.say("La veste n’est plus rouge.");
    s.check(
        "De quelle couleur est la veste ?",
        &["écarté"],
        &["est rouge"],
    );
    s.check(
        "De quelle couleur était la veste avant ?",
        &["rouge"],
        &["jaune"],
    );
    s.check("Et la cape ?", &["jaune"], &["rouge"]);
}

#[test]
fn a_retracted_graph_observation_is_not_current_discourse() {
    let mut s = Session::open();
    s.say("Le vélo est rouge.");
    s.say("Non, le vélo est bleu.");
    assert_eq!(s.0["act"], "observe");
    s.check("De quelle couleur est le vélo ?", &["bleu"], &["rouge"]);
}

#[test]
fn keep_both_assignments_separate_from_facts_until_selection() {
    for (ordinal, i) in [("La première option.", 0), ("La deuxième.", 1)] {
        let mut s = Session::open();
        s.say("La toile est jaune et la chaise est verte.");
        s.check("Finalement rose, orange.", &["?", "toile", "chaise"], &[]);
        let claim = s.id();
        let pending = s.0["world"]["projection"].clone();
        assert_eq!(pending["options"].as_array().unwrap().len(), 2);
        assert!(pending["edges"].as_array().unwrap().is_empty());
        s.say("Merci beaucoup.");
        let backup = s.0.clone();
        s.say(ordinal);
        let edges = &s.0["world"]["projection"]["edges"];
        assert_eq!(edges.as_array().unwrap().len(), 2);
        for n in 0..2 {
            assert_eq!(edges[n]["source"], claim);
            for k in ["value", "subject", "span", "replaces"] {
                assert_eq!(edges[n][k], pending["options"][i][n][k]);
            }
        }
        let mut fork = Session(backup);
        fork.say("La toile est noire.");
        fork.say(ordinal);
        assert_ne!(fork.0["act"], "grounding_v8_revise");
        fork.check(
            "De quelle couleur est la toile ?",
            &["noire"],
            &["rose", "orange"],
        );
    }
}

#[test]
fn different_determiners_do_not_split_roles_on_one_item() {
    let mut s = Session::open();
    s.check("J’ai reçu une lettre pour Nora.", &["pour Nora"], &[]);
    s.say("Je rentre de voyage. La lettre est chez Hugo.");
    s.check("Aya l’a récupérée.", &["Aya"], &["Hugo"]);
    s.check("Qui l’a maintenant ?", &["Aya"], &["Hugo", "Nora"]);
    s.check(
        "Et à la base, elle est pour qui ?",
        &["Nora"],
        &["Hugo", "Aya"],
    );
}
