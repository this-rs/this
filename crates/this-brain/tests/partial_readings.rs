//! Public contract tests. These fixtures project a graph locally. The
//! browser qualification uses the host's actual OBrain readback instead.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}
fn next(s: &mut Value, t: &str) -> Value {
    let request = json!({"op":"turn","records":s["records"],"require_graph":true,
        "actual_graph":s["graph"],"input_mode":"text","text":t,"allow_public_research":false});
    let r = lab_turn(&request).unwrap();
    let prefix = s["records"].as_array().unwrap();
    assert_eq!(&r["records"].as_array().unwrap()[..prefix.len()], prefix);
    assert!(r["tool_request"].is_null() && r["avatar_request"].is_null());
    *s = r.clone();
    r
}

fn readonly(r: &Value) {
    for effect in r["turn_receipt"]["effects"].as_array().unwrap() {
        assert!(matches!(
            effect["kind"].as_str(),
            Some("episode" | "open_question")
        ))
    }
}

#[test]
fn sort_partials_at_the_precision_requested() {
    let mut s = start();
    next(&mut s, "J’ai mis ma clé rouge dans le tiroir.");
    next(&mut s, "J’ai rangé ma clé verte dans le salon.");
    let question = next(&mut s, "Où est ma clé ?");
    readonly(&question);
    let p = &question["world"]["interpretation"];
    assert_eq!(p["refinement"]["forms"].as_array().unwrap().len(), 2);
    assert_eq!(p["selection"]["scales"].as_array().unwrap().len(), 2);
    assert_eq!(p["conclusion"]["mode"], "ask");
    let mut other = lab_turn(&json!({"op":"inspect","records":s["records"]})).unwrap();
    let result = next(&mut s, "La verte.");
    readonly(&result);
    assert!(result["text"].as_str().unwrap().contains("salon"));
    assert!(
        next(&mut other, "La rouge.")["text"]
            .as_str()
            .unwrap()
            .contains("tiroir")
    );
    let mut joint = start();
    next(&mut joint, "Mon sac est dans la cave.");
    next(&mut joint, "Ma valise est dans la cave.");
    let answer = next(&mut joint, "Il est où ?");
    assert_eq!(
        answer["world"]["interpretation"]["conclusion"]["roles"]["consensus"],
        "2"
    );
    assert!(answer["text"].as_str().unwrap().contains("cave"));
    readonly(&answer);
}
#[test]
fn partial_move_commits_only_the_version_the_speaker_identified() {
    let mut s = start();
    next(&mut s, "J’ai mis ma clé rouge dans le tiroir.");
    next(&mut s, "J’ai rangé ma clé verte dans le salon.");
    let q = next(&mut s, "Finalement j’ai glissé ma clé dans mon sac.");
    readonly(&q);
    let mut fork = s.clone();
    let a = next(&mut s, "La verte.");
    assert_eq!(next(&mut fork, "La verte.")["records"], a["records"]);
    assert_eq!(a["turn_receipt"]["effects"].as_array().unwrap().len(), 3);
    assert!(
        next(&mut s, "Où est ma clé rouge ?")["text"]
            .as_str()
            .unwrap()
            .contains("tiroir")
    );
    assert!(
        next(&mut s, "Où est ma clé verte ?")["text"]
            .as_str()
            .unwrap()
            .contains("sac")
    );
}
#[test]
fn discourse_marker_is_not_a_binding() {
    let mut s = start();
    next(&mut s, "Nora est née à Metz et Inès est née à Sète.");
    let q = next(&mut s, "Finalement, elle est née à Nice.");
    readonly(&q);
    assert_eq!(q["act"], "grounding_v4_bind");
    let mut fork = s.clone();
    assert!(
        next(&mut s, "Où est née Inès ?")["text"]
            .as_str()
            .unwrap()
            .contains("Sète")
    );
    next(&mut fork, "Nora.");
    assert!(
        next(&mut fork, "Où est née Nora ?")["text"]
            .as_str()
            .unwrap()
            .contains("Nice")
    );
    assert!(
        next(&mut fork, "Et Inès ?")["text"]
            .as_str()
            .unwrap()
            .contains("Sète")
    );
}
#[test]
fn explicit_actor_is_required_even_without_typography() {
    let mut s = start();
    next(&mut s, "Célia a 6 livres.");
    for query in [
        "Combien de livres a Nina ?",
        "combien de livres a nina ?",
        "Nina a combien de livres ?",
    ] {
        let r = next(&mut s, query);
        readonly(&r);
        assert_eq!(r["act"], "grounding_v4_reserve");
        assert!(!r["text"].as_str().unwrap().contains('6'));
    }
}
#[test]
fn no_facts_from_modal_or_quoted_moves() {
    for line in [
        "Paul dit « j’ai glissé ma carte dans mon sac ».",
        "Si j’avais glissé ma carte dans mon sac, elle y serait encore.",
        "J’ai glissé ma carte dans mon sac ?",
    ] {
        let mut s = start();
        next(&mut s, "J’ai mis ma carte dans le tiroir.");
        readonly(&next(&mut s, line));
        assert!(
            next(&mut s, "Où est ma carte ?")["text"]
                .as_str()
                .unwrap()
                .contains("tiroir")
        );
    }
}
#[test]
fn short_or_embedded_nouns_do_not_alias_an_unrelated_object() {
    for subject in ["le CD", "le lac", "le zip"] {
        let mut s = start();
        next(&mut s, "Ma valise est dans la cave.");
        let move_record = next(&mut s, &format!("J’ai glissé {subject} dans la poche."));
        assert!(
            move_record["turn_receipt"]["effects"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e["kind"] != "retract")
        );
        assert!(
            next(&mut s, "Où est ma valise ?")["text"]
                .as_str()
                .unwrap()
                .contains("cave")
        );
    }
    let mut s = start();
    next(&mut s, "Ma valise rouge est chez Léa.");
    next(&mut s, "Ma valise verte est chez Max.");
    let q = next(&mut s, "Où est ma valise ?");
    assert_eq!(
        q["world"]["interpretation"]["conclusion"]["roles"]["role"],
        "entity"
    );
    assert!(
        next(&mut s, "La verte.")["text"]
            .as_str()
            .unwrap()
            .contains("Max")
    );
}
#[test]
fn indefinite_head_does_not_replace_a_longer_subject() {
    let mut s = start();
    next(&mut s, "Ma carte de piscine est dans la poche.");
    let q = next(&mut s, "J’ai glissé une carte dans mon sac.");
    readonly(&q);
    assert_eq!(q["act"], "grounding_v4_ask");
    assert!(
        next(&mut s, "Où est ma carte de piscine ?")["text"]
            .as_str()
            .unwrap()
            .contains("poche")
    );
}
