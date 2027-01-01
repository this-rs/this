//! Social replies use speaker episodes, never new facts or simulated actions.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn say(session: &mut Value, text: &str) -> String {
    let request = json!({"op":"turn","records":session["records"],"text":text,
        "input_mode":"text","actual_graph":session["graph"],"require_graph":true,
        "allow_public_research":true});
    let result = lab_turn(&request).unwrap();
    let reply = result["text"].as_str().unwrap().to_string();
    eprintln!("{text}: {} {reply}", result["act"]);
    assert!(result["tool_request"].is_null() && result["avatar_request"].is_null());
    let check = lab_turn(&json!({"op":"inspect","records":result["records"],
            "require_graph":true,"actual_graph":result["graph"]}))
    .unwrap();
    assert_eq!(result["records"], check["records"]);
    if result["world"]["schema"] == "this-discourse/8" {
        assert_eq!(result["world"]["authority"], false);
        assert_eq!(result["world"]["writes"], "episode_only");
    }
    *session = result;
    reply
}
fn fresh() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}

#[test]
fn the_speakers_achievement_can_support_a_reaction_after_an_aside() {
    let mut s = fresh();
    let text = "Après trois semaines, j’ai réussi à me lancer sur scène !";
    let reply = say(&mut s, text);
    assert!(reply.contains("Bravo"));
    assert_eq!(
        s["world"]["interpretation"]["conclusion"]["operation"],
        "social_celebrate"
    );
    assert_eq!(s["records"][0]["body"]["input"], text);
    let id = s["records"][0]["digest"].clone();
    say(&mut s, "Merci !");
    let continuation = say(&mut s, "Ça se fête, tu crois ?");
    assert!(continuation.contains("te lancer sur scène"));
    assert_eq!(
        s["world"]["interpretation"]["conclusion"]["operation"],
        "exp_encourage"
    );
    assert_eq!(
        s["world"]["interpretation"]["conclusion"]["evidence"][0],
        id
    );
    assert_eq!(s["self"]["observations"], 0);
}

#[test]
fn bounded_story_sources_do_not_claim_to_perceive_or_act() {
    let mut s = fresh();
    say(
        &mut s,
        "J’ai égaré mes écouteurs. La dernière fois je lisais dans le salon.",
    );
    let reply = say(&mut s, "Où regarder en premier ?");
    assert!(reply.contains("dans le salon") && reply.contains("commencerais"));
    assert!(!reply.contains("se trouvent"));
    assert_eq!(
        s["world"]["interpretation"]["conclusion"]["operation"],
        "exp_search"
    );
    assert_eq!(s["self"]["observations"], 0);
}

#[test]
fn someone_elses_story_does_not_certify_an_outcome_for_the_speaker() {
    for t in [
        "Mon ami dit « J’ai réussi à me lancer ! »",
        "Je n’ai pas réussi à me lancer.",
        "Si j’avais réussi à me lancer, qu’aurais-tu dit ?",
    ] {
        let mut s = fresh();
        let reply = say(&mut s, t);
        assert!(!reply.contains("Bravo"));
        assert_ne!(
            s["world"]["interpretation"]["conclusion"]["operation"],
            "exp_success"
        );
    }
}

#[test]
fn a_request_for_the_floor_is_distinct_from_a_request_for_experience() {
    let mut s = fresh();
    let open = say(&mut s, "Je peux te confier quelque chose ?");
    assert!(open.contains("écoute"));
    let reply = say(
        &mut s,
        "Ça t’est déjà arrivé de perdre tes moyens en public ?",
    );
    assert!(reply.contains("vécu personnel"));
    assert_eq!(
        s["world"]["interpretation"]["conclusion"]["operation"],
        "exp_persona"
    );
}

#[test]
fn the_social_graph_keeps_its_own_question_and_style_witnesses() {
    let mut s = fresh();
    say(&mut s, "Pas de question.");
    let reply = say(&mut s, "Hier j’ai terminé mon aquarelle.");
    assert!(!reply.contains('?'));
    let social = &s["world"]["social_exchange"];
    assert_eq!(social["proof"]["known_holds"], true);
    assert_eq!(social["nodes"][0]["kind"], "reported_event");
    assert_eq!(s["self"]["observations"], 0);
}

#[test]
fn imperfect_tense_does_not_turn_a_repair_into_a_reminiscence() {
    let mut s = fresh();
    say(&mut s, "Je peux te raconter une histoire ?");
    for t in ["Je voulais dire Malik.", "Non, je parlais de Selma."] {
        say(&mut s, t);
        let op = s["world"]["interpretation"]["conclusion"]["operation"]
            .as_str()
            .unwrap_or_default();
        assert!(!op.starts_with("exp_"), "{t} was claimed by {op}");
    }
}
