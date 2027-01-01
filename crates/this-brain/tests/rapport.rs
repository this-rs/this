//! Dialogue-level invariants against the native graph and journal, not a list
//! of expected response strings. The public research flag is deliberately on.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}
fn next(s: &mut Value, input: &str) -> Value {
    let v = lab_turn(
        &json!({"op":"turn","records":s["records"],"require_graph":true,
        "actual_graph":s["graph"],"input_mode":"text","text":input,"allow_public_research":true}),
    )
    .unwrap();
    eprintln!("{input} -> {} {}", v["act"], v["text"]);
    assert!(v["tool_request"].is_null() && v["avatar_request"].is_null());
    let effects = v["turn_receipt"]["effects"].as_array().unwrap();
    assert_eq!(effects.len(), 1, "{input}: {effects:?}");
    assert_eq!(effects[0]["kind"], "episode");
    *s = v.clone();
    v
}
fn answer(s: &Value) -> &str {
    s["text"].as_str().unwrap()
}

#[test]
fn continuity_distinguishes_reports_from_persona_and_health_facts() {
    let mut s = start();
    next(&mut s, "Bonjour !");
    let a = next(&mut s, "Plutôt mal, et toi ?");
    let b = next(
        &mut s,
        "Je me sens épuisée après une longue journée de travail.",
    );
    let graph = &b["world"]["social_exchange"];
    assert_eq!(graph["nodes"][1]["kind"], "user_situation");
    assert_eq!(graph["prior_episode"], a["turn_receipt"]["head"]);
    assert_eq!(graph["strategy"]["proved"], true);
    assert!(graph["strategy"]["candidates"].as_array().unwrap().len() > 3);
    assert_ne!(a["text"], b["text"]);
    let c = next(&mut s, "Et toi, tu as passé une bonne journée ?");
    assert!(answer(&c).contains("pas de journée personnelle"));
    assert!(!answer(&c).contains("comment vas-tu"));
    let d = next(&mut s, "Comment je me sentais ?");
    assert_eq!(
        d["world"]["social_continuity"]["prior_episode"],
        b["turn_receipt"]["head"]
    );
    assert!(answer(&d).contains("épuisée"));
    let e = next(&mut s, "Je vais mieux maintenant.");
    assert_eq!(
        e["world"]["social_exchange"]["strategy"]["prior_report"],
        b["turn_receipt"]["head"]
    );
    assert_eq!(e["self"]["observations"], 0);
}

#[test]
fn register_and_ending_have_scope_and_are_replayable() {
    let mut s = start();
    let a = next(&mut s, "Vouvoyez-moi, s’il vous plaît.");
    assert!(answer(&a).contains("vous vouvoie"));
    let b = next(&mut s, "Tu es disponible pour discuter ?");
    assert!(answer(&b).contains("vous"));
    assert_eq!(
        b["world"]["social_exchange"]["strategy"]["preferences"][0],
        a["turn_receipt"]["head"]
    );
    let c = next(&mut s, "Merci, et bonne soirée !");
    assert!(answer(&c).contains("Bonne soirée") && !answer(&c).contains('?'));
    let d = next(&mut s, "On peut se tutoyer ?");
    assert!(answer(&d).contains("te tutoie"));
    next(&mut s, "Ne me pose plus de questions.");
    let e = next(&mut s, "Je suis un peu anxieuse ce soir.");
    assert!(!answer(&e).contains('?'));
    let reopened = lab_turn(
        &json!({"op":"inspect","records":s["records"],"require_graph":true,
        "actual_graph":s["graph"]}),
    )
    .unwrap();
    assert_eq!(reopened["records"], s["records"]);
}

#[test]
fn evidence_for_each_speaker_and_no_recursive_interrogation() {
    let mut s = start();
    let a = next(&mut s, "Je suis fatigué.");
    assert_eq!(a["self"]["observations"], 0);
    let b = next(&mut s, "Et toi ?");
    assert!(!answer(&b).contains('?'));
    assert_eq!(
        b["world"]["social_exchange"]["nodes"][0]["actor"],
        "local_persona"
    );
    let c = next(&mut s, "Et toi ?");
    assert_ne!(b["text"], c["text"]);
    assert!(!answer(&c).contains('?'));
    let d = next(&mut s, "Je vais bien mais je suis un peu stressé, merci.");
    assert_eq!(
        d["world"]["social_exchange"]["nodes"][0]["kind"],
        "user_status_positive"
    );
    assert_eq!(
        d["world"]["social_exchange"]["nodes"][1]["kind"],
        "user_status_negative"
    );
}

#[test]
fn quoted_register_cannot_replace_a_preference() {
    let mut s = start();
    next(&mut s, "Je préfère le vouvoiement.");
    next(&mut s, "La phrase « tutoie-moi » est une citation.");
    let a = next(&mut s, "Comment vas-tu aujourd’hui ?");
    assert_eq!(a["world"]["social_exchange"]["strategy"]["formal"], true);
    assert!(answer(&a).contains("vous"));
    let b = next(&mut s, "Non merci.");
    assert!(!answer(&b).contains('?'));
}

#[test]
fn reciprocal_personal_question_requires_the_users_own_declaration() {
    for (input, attr) in [
        ("J’aime les oiseaux.", "goûts personnels"),
        ("Je m’appelle Léandre.", "Iris"),
        ("J’habite à Die.", "domicile"),
    ] {
        let s = start();
        let mut s = lab_turn(
            &json!({"op":"turn","records":s["records"],"require_graph":true,
             "actual_graph":s["graph"],"input_mode":"text","text":input}),
        )
        .unwrap();
        let a = next(&mut s, "Et toi ?");
        assert!(
            answer(&a).contains(attr),
            "{input} {} {}",
            a["act"],
            a["text"]
        );
        assert_eq!(
            a["world"]["social_exchange"]["nodes"][0]["actor"],
            "local_persona"
        );
        assert!(a["world"]["social_exchange"]["prior_observation"].is_string());
    }
    let mut s = start();
    let a = next(&mut s, "Et toi, tu aimes les animaux ?");
    assert!(answer(&a).contains("goûts personnels"));
    assert!(answer(&a).contains("les animaux"));
    let b = next(&mut s, "Et vous, vous aimez la voile ?");
    assert!(answer(&b).contains("vous"));
}
