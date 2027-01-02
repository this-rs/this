//! Exercise the public journal route, including re-opening the graph
//! between the interruption and its resolution.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

fn start() -> Value {
    lab_turn(&json!({"op":"inspect","records":[]})).unwrap()
}

fn next(s: &mut Value, input: &str) -> String {
    let response = lab_turn(
        &json!({"op":"turn","records":s["records"],"require_graph":true,
        "actual_graph":s["graph"],"input_mode":"text","text":input,"allow_public_research":false}),
    )
    .unwrap();
    let answer = response["text"].as_str().unwrap().to_string();

    assert!(response["tool_request"].is_null());
    let prefix = s["records"].as_array().unwrap();
    assert_eq!(
        &response["records"].as_array().unwrap()[..prefix.len()],
        prefix
    );
    if response["act"]
        .as_str()
        .unwrap()
        .starts_with("grounding_v5")
    {
        let changes = response["turn_receipt"]["effects"].as_array().unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0]["kind"], "episode");
    }
    *s = response;
    answer
}

#[test]
fn spelling_correction_after_an_interruption_is_local() {
    let mut s = start();
    assert!(next(&mut s, "Hello, je m’appelle Gael.").contains("Gael"));
    next(&mut s, "Tu es toujours là ?");
    let mut other=lab_turn(&json!({"op":"inspect","records":s["records"],"require_graph":true,"actual_graph":s["graph"]})).unwrap();
    assert!(
        next(
            &mut s,
            "Gaël, pardon, il manquait le tréma dans mon prénom."
        )
        .contains("Gaël")
    );
    assert!(next(&mut s, "Tu l’écris comment ?").contains("Gaël"));
    let forms = s["world"]["interpretation"]["refinement"]["forms"]
        .as_array()
        .unwrap();
    assert!(
        forms
            .iter()
            .any(|f| f["roles"]["incompatible"] == "superseded_address"
                && f["roles"]["answer"] == "Gael")
    );
    assert!(next(&mut s, "Dis-moi bonjour avec mon prénom.").contains("Bonjour Gaël"));
    assert!(next(&mut s, "Quel est mon prénom ?").contains("Gaël"));
    assert!(next(&mut s, "Et mon prénom avant la correction ?").contains("Gael"));
    assert!(next(&mut other, "Dis-moi bonjour avec mon prénom.").contains("Bonjour Gael"));
}

#[test]
fn given_name_and_address_preference_have_different_witnesses() {
    let mut s = start();
    assert!(next(&mut s, "Moi c’est Eugénie, enchantée !").contains("Eugénie"));
    next(&mut s, "Tu peux m’appeler Génie.");
    next(&mut s, "La phrase « Appelle-moi Lola » est une citation.");
    assert!(next(&mut s, "Tu m’appelles comment ?").contains("Génie"));
    assert!(
        s["world"]["interpretation"]["refinement"]["forms"]
            .as_array()
            .unwrap()
            .len()
            >= 2
    );
    assert!(next(&mut s, "Et mon prénom ?").contains("Eugénie"));
    next(&mut s, "Appelle-moi plutôt Ninie.");
    assert!(next(&mut s, "Dis-moi bonsoir avec mon surnom.").contains("Bonsoir Ninie"));
    assert!(next(&mut s, "Et mon prénom ?").contains("Eugénie"));
}

#[test]
fn invitation_scope_and_timing_change_the_preferred_witness() {
    let mut s = start();
    next(&mut s, "Je fais du théâtre. Ça t’intéresse ?");
    let q = next(&mut s, "Pose-moi une question là-dessus.");
    assert!(q.contains("théâtre") && q.ends_with('?'));
    next(&mut s, "J’ai retrouvé mon parapluie.");
    let a = next(&mut s, "De quoi je te parlais avant le parapluie ?");
    assert!(a.contains("théâtre") && !a.contains("parapluie"));
    let c = &s["world"]["interpretation"]["conclusion"];
    assert_eq!(c["evidence"].as_array().unwrap().len(), 2);
    let b = next(
        &mut s,
        "Et de quoi je te parlais avant mon départ en montgolfière ?",
    );
    assert!(!b.contains("théâtre"));
}

#[test]
fn the_source_is_a_speaker_description_only() {
    let mut s = start();
    next(&mut s, "Tu me vois ?");
    assert!(next(&mut s, "De quelle couleur est ma casquette ?").contains("ne peux pas"));
    next(&mut s, "Vert olive.");
    next(&mut s, "Tu es là ?");
    let a = next(&mut s, "Comment tu connais sa couleur ?");
    assert!(a.contains("Vert olive") && a.contains("écrivant"));
}

#[test]
fn unobserved_events_and_private_views_stay_unknown() {
    for (q, cue) in [
        ("Et toi, tu as déjà conduit un tracteur ?", "vécu"),
        ("Tu sais s’il pleut chez moi ?", "météo"),
        ("Il m’en veut ?", "ne peux pas savoir"),
        (
            "Vous vous souvenez de ma dernière escapade ?",
            "retrouve pas",
        ),
    ] {
        assert!(next(&mut start(), q).contains(cue));
    }
}

#[test]
fn a_history_question_is_not_a_witness_to_either_detail() {
    let mut s = start();
    next(
        &mut s,
        "Vous vous souvenez de ma dernière destination de voyage ?",
    );
    next(&mut s, "C’était à Bruges.");
    let a = next(&mut s, "Avec qui ?");
    assert!(a.contains("ne sais pas"));
    next(&mut s, "Avec mes voisins.");
    let a = next(&mut s, "Vous savez où je suis allé et avec qui ?");
    assert!(a.contains("Bruges") && a.contains("mes voisins"));
}

#[test]
fn feelings_can_coexist_across_turns() {
    let mut s = start();
    next(&mut s, "J’ai le trac avant ma présentation.");
    next(&mut s, "En même temps, j’ai hâte.");
    let a = next(&mut s, "C’est contradictoire ?");
    assert!(a.contains("trac") && a.contains("hâte"));
}

#[test]
fn the_two_roles_can_be_introduced_together() {
    let mut s = start();
    let a = next(&mut s, "Je m’appelle Salomé, mais appelle-moi Sam.");
    assert!(a.contains("Salomé") && a.contains("Sam"), "{a}");
    next(&mut s, "Mon amie s’appelle Maud.");
    assert!(next(&mut s, "Quel est mon surnom ?").contains("Sam"));
    assert!(next(&mut s, "Quel est mon prénom ?").contains("Salomé"));
}

#[test]
fn a_third_party_correction_does_not_replace_the_speakers_name() {
    let mut s = start();
    next(&mut s, "Je m’appelle Salomé, mais appelle-moi Sam.");
    next(&mut s, "Inès prend du thé et Jade du café.");
    next(&mut s, "Finalement, elle préfère une infusion.");
    next(&mut s, "Je voulais dire Jade.");
    assert_ne!(
        s["world"]["interpretation"]["conclusion"]["operation"],
        "social_name_repair"
    );
    let a = next(&mut s, "Quel est mon prénom ?");
    assert!(a.contains("Salomé") && !a.contains("Jade"), "{a}");
    assert!(next(&mut s, "Et mon surnom ?").contains("Sam"));
}

#[test]
fn a_visual_attribute_cannot_jump_between_targets() {
    let mut s = start();
    next(&mut s, "Tu me vois ?");
    next(&mut s, "De quelle couleur est ma casquette ?");
    next(&mut s, "Rouge.");
    let unknown = next(&mut s, "De quelle couleur est la voiture ?");
    assert!(!unknown.to_lowercase().contains("rouge"), "{unknown}");
    assert_eq!(
        s["world"]["interpretation"]["conclusion"]["mode"],
        "abstain"
    );
    next(&mut s, "Bleu.");
    next(&mut s, "En fait, vert.");
    let original = next(&mut s, "De quelle couleur est la casquette ?");
    assert!(
        original.contains("Rouge") && !original.contains("vert"),
        "{original}"
    );
    let revised = next(&mut s, "Quelle est la couleur de la voiture ?");
    assert!(
        revised.contains("vert") && !revised.contains("Rouge"),
        "{revised}"
    );
}

#[test]
fn a_trip_ordinal_scopes_the_destination_and_companions() {
    let mut s = start();
    let latest = "Vous vous souvenez de ma dernière destination de voyage ?";
    let earliest = "Vous vous souvenez de ma première destination de voyage ?";
    next(&mut s, latest);
    next(&mut s, "C’était à Bruges.");
    let unknown = next(&mut s, earliest);
    assert!(!unknown.contains("Bruges"), "{unknown}");
    assert_eq!(
        s["world"]["interpretation"]["conclusion"]["mode"],
        "abstain"
    );
    next(&mut s, "C’était à Namur.");
    assert!(next(&mut s, latest).contains("Bruges"));
    assert!(next(&mut s, earliest).contains("Namur"));
}
