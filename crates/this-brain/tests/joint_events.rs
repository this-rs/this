//! Public contract. Replay every prefix, including all retractions.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

struct Session(Value);
impl Session {
    fn new() -> Self {
        Self(lab_turn(&json!({"op":"inspect","records":[]})).unwrap())
    }
    fn next(&mut self, text: &str) -> String {
        let prefix = &self.0["records"];
        let result=lab_turn(&json!({"op":"turn","records":prefix,"text":text,"input_mode":"text","actual_graph":self.0["graph"],"require_graph":true,"allow_public_research":false})).unwrap();
        let r = result["records"].as_array().unwrap();
        assert_eq!(
            &r[..prefix.as_array().unwrap().len()],
            prefix.as_array().unwrap()
        );
        assert!(result["tool_request"].is_null() && result["avatar_request"].is_null());
        if result["world"]["schema"] == "this-discourse/9" {
            let proof = &result["world"];
            let selection = &proof["interpretation"]["selection"];
            assert!(selection["candidates"].as_array().unwrap().len() >= 2);
            for id in proof["projection"]["dependencies"]
                .as_array()
                .into_iter()
                .flatten()
            {
                assert!(
                    prefix
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|r| &r["digest"] == id)
                )
            }
            lab_turn(&json!({"op":"inspect","records":r,"actual_graph":result["graph"],"require_graph":true})).unwrap();
        }
        let out = result["text"].as_str().unwrap().to_lowercase();
        eprintln!("{text}: {} {out}", result["act"]);
        self.0 = result;
        out
    }
}
#[test]
fn revision_invalidates_the_premise_across_readers() {
    let mut s = Session::new();
    s.next("La veste est rouge.");
    s.next("Si la veste est rouge alors la veste est fragile.");
    s.next("La veste est bleue.");
    let records = s.0["records"].as_array().unwrap();
    assert!(
        records
            .iter()
            .any(|r| r["body"]["kind"] == "retract" && r["body"]["target"] == records[0]["digest"])
    );
    assert!(s.next("De quelle couleur est la veste ?").contains("bleue"));
    let about = s.next("Parle-moi de la veste.");
    assert!(about.contains("bleue") && !about.contains("fragile") && !about.contains("rouge"));
    s.next("Changeons de sujet.");
    let reply = s.next("De quelle couleur est la veste ?");
    assert!(reply.contains("bleue") && !reply.contains("rouge"))
}

#[test]
fn reservation_does_not_replace_a_confirmed_value() {
    for hedge in ["à confirmer", "pas confirmé", "sans certitude"] {
        let mut s = Session::new();
        s.next("Le colis est pour Nora.");
        let size = s.0["records"].as_array().unwrap().len();
        s.next(&format!("Le colis est pour Sabine, {hedge}."));
        assert_eq!(s.0["records"].as_array().unwrap().len(), size + 1);
        let a = s.next("Le colis est pour qui ?");
        assert!(!a.contains("sabine") && a.contains("nora"));
    }
}

#[test]
fn a_contradiction_cannot_be_a_certain_predecessor() {
    let mut s = Session::new();
    s.next("La veste est rouge.");
    s.next("La veste n’est pas rouge.");
    s.next("Finalement orange.");
    let response = s.next("De quelle couleur était la veste avant ?");
    assert!(response.contains("contredisent") && !response.contains("était rouge"));
}

#[test]
fn pending_transfer_is_resolved_on_its_frozen_domain_after_an_aside() {
    for reverse in [false, true] {
        let mut s = Session::new();
        let mut first = ["Le colis est pour Nora.", "La lettre est chez Hugo."];
        if reverse {
            first.reverse()
        }
        for x in first {
            s.next(x);
        }
        let ask = s.next("En rentrant de la piscine, Aya l’a récupérée.");
        assert!(ask.contains('?') && ask.contains("colis") && ask.contains("lettre"));
        let p = &s.0["world"];
        assert_eq!(p["references"]["presented"].as_array().unwrap().len(), 2);
        assert!(p["projection"]["edges"].as_array().unwrap().is_empty());
        let claim = s.0["records"].as_array().unwrap().last().unwrap()["digest"].clone();
        s.next("Le paquet est pour Elsa.");
        let reply = s.next("La lettre.");
        assert!(reply.contains("aya") && reply.contains("lettre") && !reply.contains("paquet"));
        assert_eq!(s.0["world"]["projection"]["edges"][0]["source"], claim);
        assert!(s.next("Qui a la lettre ?").contains("aya"));
        assert!(!s.next("Qui a le colis ?").contains("aya"));
    }
}

#[test]
fn changing_a_clock_does_not_change_the_other_event() {
    let mut s = Session::new();
    s.next("Mon train part à 8 h 30.");
    s.next("Mon avion décolle à 18 h.");
    let q = s.next("J’ai mal lu, le départ est à 9 h.");
    assert!(q.contains('?') && q.contains("train") && q.contains("avion"));
    s.next("J’ai raté mon bus.");
    s.next("Le train.");
    let train = s.next("À quelle heure part mon train ?");
    assert!(train.contains("9 h") && !train.contains("18 h"));
    assert!(
        s.next("Et à quelle heure décolle mon avion ?")
            .contains("18 h")
    );
    assert!(
        s.next("À quelle heure partait mon train avant ?")
            .contains("8 h 30")
    );
}

#[test]
fn a_transfer_preserves_ownership() {
    let mut s = Session::new();
    s.next("Eva m’a prêté son vélo.");
    s.next("Je l’ai passé à Léo.");
    assert!(s.next("Qui l’a ?").contains("léo"));
    let owned = s.next("Il appartient à qui ?");
    assert!(owned.contains("eva") && !owned.contains("léo"));
}

#[test]
fn a_replacement_keeps_the_other_fields_and_the_old_date() {
    let mut s = Session::new();
    s.next("On se retrouve devant le musée à 13h.");
    s.next("Il y a des travaux, on se rejoint devant la gare à la place.");
    assert!(s.next("On se retrouve où ?").contains("gare"));
    assert!(s.next("Et à quelle heure ?").contains("13 h"));
    let mut other = Session::new();
    other.next("Une affiche à Nice en 1971.");
    other.next("Je rectifie, 1973 et pas 1971.");
    assert!(other.next("Quelle année ?").contains("1973"));
    assert!(other.next("Et avant ?").contains("1971"));
    assert!(other.next("C’était où ?").contains("nice"));
}

#[test]
fn an_unrelated_subject_cannot_steal_a_version() {
    let mut s = Session::new();
    s.next("Le train part à 8h.");
    let unknown = s.next("Le bus part à quelle heure ?");
    assert!(!unknown.contains("8 h"));
    s.next("Le bus part à 10h.");
    assert!(s.next("À quelle heure part le train ?").contains("8 h"));
    assert!(s.next("Et le bus ?").contains("10 h"));
    let mut s = Session::new();
    s.next("La veste est rouge.");
    s.next("La veste est bleue.");
    s.next("La veste est bleue.");
    s.next("La robe est finalement verte.");
    assert!(s.next("De quelle couleur est la veste ?").contains("bleue"));
    s.next("La veste est orange.");
    let summary = s.next("Parle-moi de la veste.");
    assert!(summary.contains("orange") && !summary.contains("bleue"));
}
#[test]
fn answers_are_consumed_once_even_when_the_predicate_changes() {
    let mut s = Session::new();
    s.next("Le colis est pour Nora.");
    s.next("La correspondance est chez Hugo.");
    assert!(s.next("Aya l’a pris.").contains('?'));
    assert!(s.next("La correspondance.").contains("aya"));
    s.next("Pour le colis merci.");
    assert!(!s.next("Qui a le colis ?").contains("aya"));
}
#[test]
fn a_location_is_not_an_assignment() {
    let mut s = Session::new();
    let msg = s.next("Lina est au cinéma.");
    assert!(!msg.contains("partie"));
    let msg = s.next("Qui est au piano ?");
    assert!(!msg.contains("partie") && !msg.contains("lina"));
}
#[test]
fn indirect_and_fictional_scopes_produce_no_verified_bindings() {
    for s in [
        "Milo a dit que le bus part à 6 h.",
        "Si mon train part à 12 h, je pars avant lui.",
        "Dans le roman, on lit « Le colis est pour Alma. »",
        "Mon train part à 16h, sans certitude.",
    ] {
        let mut d = Session::new();
        d.next(s);
        let pr = &d.0["world"]["projection"];
        assert!(pr["edges"].as_array().is_none_or(|a| a.is_empty()));
        assert!(
            !d.0["records"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["body"]["kind"] == "observation")
        );
    }
}

#[test]
fn revising_an_intention_does_not_change_the_observed_world() {
    let mut s = Session::new();
    s.next("Ma porte est rouge.");
    let plan = s.next("Je compte repeindre ma porte en vert.");
    assert!(plan.contains("prévois") && plan.contains("vert"));
    let update = s.next("Finalement, j'ai choisi du bleu.");
    assert!(update.contains("prévois") && update.contains("bleu"));
    assert!(s.next("Quelle couleur ai-je choisie ?").contains("bleu"));
    assert!(s.next("De quelle couleur est ma porte ?").contains("rouge"));
}

#[test]
fn the_setting_of_a_dated_event_is_not_a_current_location() {
    let mut s = Session::new();
    s.next("Une affiche à Tours en 1972.");
    let place = s.next("C'était où ?");
    assert!(place.contains("à tours") && !place.contains("est à"));
    assert_eq!(
        s.0["world"]["interpretation"]["conclusion"]["operation"],
        "access_event"
    );
    assert!(s.next("Quelle année ?").contains("1972"));
}
