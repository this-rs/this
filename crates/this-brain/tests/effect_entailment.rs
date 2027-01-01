//! Public journal tests, independent of the lexical compatibility metrics.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

#[derive(Default)]
struct Thread(Value);
impl Thread {
    fn send(&mut self, text: &str) -> String {
        let records = self.0.as_array().cloned().unwrap_or_default();
        let graph = lab_turn(&json!({"op":"inspect","records":records})).unwrap()["graph"].clone();
        let out=lab_turn(&json!({"op":"turn","text":text,"input_mode":"text","actual_graph":graph,"require_graph":true,"records":records})).unwrap();
        let reply = out["text"].as_str().unwrap().to_lowercase();
        eprintln!("{text} => {} {reply}", out["act"]);
        assert!(out["tool_request"].is_null() && out["avatar_request"].is_null());
        self.0 = out["records"].clone();
        assert_eq!(&self.0.as_array().unwrap()[..records.len()], records);
        if matches!(
            out["world"]["schema"].as_str(),
            Some("this-discourse/10" | "this-discourse/11")
        ) && matches!(
            out["act"].as_str(),
            Some(
                "grounding_v10_recall"
                    | "grounding_v10_revise"
                    | "grounding_v10_listen"
                    | "grounding_v11_recall"
                    | "grounding_v11_revise"
                    | "grounding_v11_listen"
            )
        ) {
            let p = &out["world"]["interpretation"]["effects"];
            assert!(p["certain"].is_string());
            assert_eq!(p["status"], "Consistent");
            assert!(
                p["checks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["verdict"] == "Follows"
                        && r["checker"].is_string()
                        && r["literal"].as_str().unwrap().starts_with("effect_"))
            );
        }
        reply
    }
}
#[test]
fn an_unresolved_edit_can_still_determine_the_sum() {
    let mut t = Thread::default();
    t.send("Le panier pèse 3 kg.");
    t.send("La malle pèse 3 kg.");
    assert!(t.send("Je corrige, 5 kg.").contains('?'));
    let n = t.0.as_array().unwrap().len();
    let sum = t.send("Combien pèsent le panier et la malle ensemble ?");
    assert!(sum.contains("8 kg"));
    assert_eq!(t.0.as_array().unwrap().len(), n + 1);
    assert!(t.send("Combien pèse la malle ?").contains('?'));
    t.send("Je reviens du jardin.");
    assert!(t.send("La malle.").contains("5 kg"));
    assert!(t.send("Combien pèse le panier ?").contains("3 kg"));
    assert!(t.send("Combien pèse la malle ?").contains("5 kg"));
    let old = t.send("Combien pesait la malle avant ?");
    assert!(old.contains("3 kg") && !old.contains('?'));
}
#[test]
fn a_third_world_can_refute_the_first_two() {
    let mut t = Thread::default();
    for msg in [
        "Le panier pèse 3 kg.",
        "La malle pèse 3 kg.",
        "Le sac pèse 6 kg.",
    ] {
        t.send(msg);
    }
    assert!(t.send("Je corrige, 5 kg.").contains('?'));
    let q = t.send("Quel est le poids total ?");
    assert!(q.contains('?') && !q.contains("kg"));
}
#[test]
fn explicit_unknown_is_not_the_previous_subject() {
    let mut t = Thread::default();
    t.send("Le vase date de 1912.");
    t.send("Le livre date de 1912.");
    t.send("Pour le vase, après vérification, 1927 au lieu de 1912.");
    assert!(t.send("De quelle année date le vase ?").contains("1927"));
    assert!(t.send("De quelle année date le livre ?").contains("1912"));
    let u = t.send("De quelle année date la revue ?");
    assert!(!u.contains("1912") && !u.contains("1927"));
}
#[test]
fn a_quoted_or_conditional_revision_cannot_become_a_premise() {
    for msg in [
        "La fiche indique « le panier pèse 9 kg ».",
        "Si le panier pèse 9 kg, il est trop lourd.",
        "On m’a dit que le panier pèse 9 kg.",
    ] {
        let mut t = Thread::default();
        t.send("Le panier pèse 3 kg.");
        t.send(msg);
        let s = t.send("Combien pèse le panier ?");
        assert!(s.contains("3 kg") && !s.contains("9 kg"));
    }
}
#[test]
fn a_permutation_commits_both_edges_or_none() {
    let mut t = Thread::default();
    t.send("Nina joue du piano, Maël joue de la trompette et moi je joue de la basse.");
    t.send("Maël et moi, on échange nos instruments.");
    let r = t.0.as_array().unwrap().last().unwrap();
    assert_eq!(
        r["body"]["reading"]["projection"]["edges"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(t.send("Quel instrument joue Maël ?").contains("basse"));
    assert!(
        t.send("Quel instrument vais-je jouer ?")
            .contains("trompette")
    );
    assert!(t.send("Quel instrument joue Nina ?").contains("piano"));
}

#[test]
fn the_order_can_be_invariant_while_the_total_is_not() {
    let mut t = Thread::default();
    t.send("Le panier pèse 2 kg.");
    t.send("La malle pèse 9 kg.");
    assert!(t.send("Je corrige, 5 kg.").contains('?'));
    assert!(t.send("Quel est le plus lourd ?").contains("malle"));
    let q = t.send("Quel est le poids total ?");
    assert!(q.contains('?') && !q.contains("kg"));
}
#[test]
fn explicit_arguments_and_their_qualifiers_must_all_be_bound() {
    let mut t = Thread::default();
    t.send("Le sac pèse 4 kg.");
    for msg in [
        "Quel est le poids du sac de Marie ?",
        "Combien pèse Anna ?",
        "Quel est le poids du sac et de Nina ensemble ?",
        "Combien coûte la montre ?",
    ] {
        assert!(!t.send(msg).contains("kg"))
    }
}
#[test]
fn an_unrelated_cancellation_and_a_planned_exchange_have_no_current_effect() {
    let mut t = Thread::default();
    t.send("Le train part à 8 h.");
    t.send("Je suis dans le train. Le concert est annulé.");
    assert!(t.send("À quelle heure part le train ?").contains("8 h"));
    let mut u = Thread::default();
    u.send("Marc joue du piano.");
    u.send("Nina joue du violon.");
    u.send("Marc et Nina, on échange les instruments demain.");
    assert!(u.send("Quel instrument joue Marc ?").contains("piano"));
}
#[test]
fn relative_mass_is_not_absolute_and_history_walks_the_chain() {
    let mut t = Thread::default();
    t.send("Le sac pèse 8 kg.");
    t.send("Le sac pèse 9 kg.");
    t.send("Le sac pèse 6 kg.");
    t.send("Le sac pèse 4 kg de moins que la caisse.");
    assert!(t.send("Combien pèse le sac ?").contains("6 kg"));
    assert!(
        t.send("Quel était le poids du sac au tout début ?")
            .contains("8 kg")
    );
}
