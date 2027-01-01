//! Exercise the public journal and recheck every prefix with its actual graph.
#![cfg(feature = "lab-dialogue")]
use serde_json::{Value, json};
use this_brain::lab_turn;

#[derive(Default)]
struct Conversation(Value);
impl Conversation {
    fn send(&mut self, text: &str) -> String {
        let before = self.0["records"].as_array().cloned().unwrap_or_default();
        let graph = lab_turn(&json!({"op":"inspect","records":before})).unwrap();
        let turn = lab_turn(&json!({
            "op":"turn", "text":text, "input_mode":"text", "records":before,
            "actual_graph":graph["graph"], "require_graph":true
        }))
        .unwrap();
        assert_eq!(&turn["records"].as_array().unwrap()[..before.len()], before);
        assert!(turn["tool_request"].is_null() && turn["avatar_request"].is_null());
        let reply = turn["text"].as_str().unwrap().to_lowercase();
        eprintln!("{text} => {} {reply}", turn["act"]);
        self.0 = turn;
        reply
    }

    fn checked_edges(&self, len: usize) -> &[Value] {
        let world = &self.0["world"];
        let proof = &world["interpretation"]["effects"];
        assert_eq!(proof["status"], "Consistent");
        assert!(proof["certain"].is_string());
        assert!(proof["checks"].as_array().unwrap().iter().any(|c| {
            c["verdict"] == "Follows"
                && c["checker"].is_string()
                && c["literal"].as_str().unwrap().starts_with("effect_")
        }));
        let edges = world["projection"]["edges"].as_array().unwrap();
        assert_eq!(edges.len(), len);
        edges
    }
}

#[test]
fn shared_measurement_span_accounts_for_both_loads() {
    for masses in [
        "J’ai deux caisses, une de 7 kg et une de 4.",
        "J’ai deux caisses, une de 4000 g et l’autre de 7 kg.",
    ] {
        let mut c = Conversation::default();
        c.send("Le chariot supporte 13 kg.");
        c.send(masses);
        let edges = c.checked_edges(2);
        assert_eq!(edges[0]["span"], edges[1]["span"]);
        assert!(c.send("Ça pèse combien en tout ?").contains("11 kg"));
        let fits = c.send("Les deux sur le chariot, ça passe ?");
        assert!(fits.contains("11 kg") && fits.contains("13 kg") && fits.contains("2 kg"));
    }
}

#[test]
fn a_relative_or_unconfirmed_load_is_not_an_asserted_pair() {
    for text in [
        "Si je prends deux caisses, une de 7 kg et une de 4.",
        "J’ai deux caisses, une de 7 kg et une de 4 kg de moins.",
        "À confirmer, deux caisses, une de 7 kg et une de 4.",
    ] {
        let mut c = Conversation::default();
        c.send(text);
        assert!(
            c.0["world"]["projection"]["edges"]
                .as_array()
                .is_none_or(Vec::is_empty)
        );
        assert!(!c.send("Ça pèse combien en tout ?").contains("11 kg"));
    }
}

#[test]
fn a_current_distribution_can_supersede_a_past_exchange() {
    let mut c = Conversation::default();
    c.send("Yuna chante, je tiens la guitare et Karel est au violon.");
    c.send("Hier Yuna et moi avons échangé nos rôles. C’est moi qui chante maintenant, Yuna a pris la guitare.");
    let edges = c.checked_edges(2);
    assert!(edges.iter().all(|e| e["replaces"]["target"].is_string()));
    assert_ne!(edges[0]["replaces"]["key"], edges[1]["replaces"]["key"]);
    assert!(c.send("Quel instrument joue Yuna ?").contains("guitare"));
    assert!(c.send("Quel instrument joue Karel ?").contains("violon"));
    let summary = c.send("Qui chante et qui joue quoi ?");
    assert!(summary.contains("yuna") && summary.contains("karel") && summary.contains("chantes"));
}

#[test]
fn a_reciprocal_edit_needs_two_actors_and_a_role_anchor() {
    let mut c = Conversation::default();
    c.send("Loïc chante, Ada est à la flûte, moi au piano.");
    c.send("Ada répare sa flûte, elle et moi on permute.");
    c.checked_edges(2);
    assert!(c.send("Quel instrument vais-je jouer ?").contains("flûte"));
    c.send("Ada regarde le piano, elle et moi on permute nos vélos.");
    c.send("Ada joue du piano, Lana et moi on permute.");
    assert!(c.send("Quel instrument joue Ada ?").contains("piano"));
}

#[test]
fn a_narrated_correction_binds_its_named_predecessor_only() {
    let mut c = Conversation::default();
    c.send("La carte date de 1929.");
    c.send("Le timbre date de 1929.");
    c.send("Je retire la carte de l’enveloppe, elle date de 1936 au lieu de 1929.");
    let edges = c.checked_edges(1);
    assert_eq!(edges[0]["value"], "1936");
    assert!(edges[0]["replaces"]["target"].is_string());
    assert!(c.send("De quelle année date le timbre ?").contains("1929"));
    assert!(c.send("De quelle année date la carte ?").contains("1936"));
    assert!(
        c.send("Au départ, de quelle année datait la carte ?")
            .contains("1929")
    );
}

#[test]
fn an_unknown_local_target_or_stale_predecessor_cannot_be_substituted() {
    let mut c = Conversation::default();
    c.send("Le carnet date de 1905.");
    for text in [
        "Je sors le carnet de la valise, la revue date de 1914 au lieu de 1905.",
        "Je sors le carnet et la revue, elle date de 1914 au lieu de 1905.",
        "Je sors le carnet de la valise, il date de 1914 au lieu de 1902.",
        "Je sors le carnet de la valise, à confirmer, 1914 au lieu de 1905.",
    ] {
        c.send(text);
        assert!(
            c.0["world"]["projection"]["edges"]
                .as_array()
                .is_none_or(Vec::is_empty)
        );
        assert!(c.send("De quelle année date le carnet ?").contains("1905"));
    }
}

#[test]
fn shared_answer_does_not_close_the_pending_slot() {
    let mut c = Conversation::default();
    c.send("L’aller a pris 15 minutes et le retour 15 minutes.");
    c.checked_edges(2);
    let response = c.send("Je corrige, 19 minutes.");
    assert!(response.contains('?') && response.contains("aller") && response.contains("retour"));
    assert_eq!(
        c.0["world"]["interpretation"]["cover"]["bindings"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(c.send("Combien de temps en tout ?").contains("34 min"));
    assert_eq!(
        c.0["world"]["interpretation"]["conclusion"]["operation"],
        "common_answer"
    );
    c.send("Je rentre du marché.");
    let mut other = Conversation(c.0.clone());
    for (state, target, first, second) in [
        (&mut c, "Le retour.", "15 min", "19 min"),
        (&mut other, "L’aller.", "19 min", "15 min"),
    ] {
        assert!(state.send(target).contains("19 min"));
        assert!(state.checked_edges(1)[0]["source"].is_string());
        assert!(state.send("Et l’aller ?").contains(first));
        assert!(state.send("Et le retour ?").contains(second));
    }
}

#[test]
fn competing_fragments_cannot_spend_the_same_version_twice() {
    let mut c = Conversation::default();
    c.send("L’aller a pris 15 minutes et le retour 21 minutes.");
    let mut other = Conversation(c.0.clone());
    c.send("Correction, 18 minutes, le retour a pris 23 minutes.");
    let edges = c.checked_edges(2);
    assert_ne!(edges[0]["replaces"]["key"], edges[1]["replaces"]["key"]);
    let chart = &c.0["world"]["interpretation"]["cover"];
    assert_eq!(chart["fragments"][0].as_array().unwrap().len(), 2);
    assert_eq!(chart["bindings"].as_array().unwrap().len(), 1);
    assert_eq!(chart["exhausted"], true);
    assert!(c.send("Combien de temps en tout ?").contains("41 min"));
    assert!(c.send("Et l’aller avant ?").contains("15 min"));
    other.send("Je rectifie, 22 minutes au lieu de 15.");
    other.checked_edges(1);
    assert!(other.send("En tout ?").contains("43 min"));
}

#[test]
fn a_shared_rate_tracks_its_own_denominator() {
    let mut c = Conversation::default();
    c.send("J’ai rempli six cartons avec quatre livres dans chaque carton.");
    let edges = c.checked_edges(2);
    assert_ne!(edges[0]["span"], edges[1]["span"]);
    assert_eq!(edges[1]["per"], "carton");
    assert!(
        c.send("Ça fait combien de livres en tout ?")
            .contains("24 livres")
    );
    c.send("Erreur de ma part, je n’ai que cinq cartons.");
    assert!(c.send("Et donc, le total ?").contains("20 livres"));
    assert!(
        !c.send("Et combien de revues en tout ?")
            .contains("20 livres")
    );
}

#[test]
fn an_exchange_needs_an_anchored_object_and_two_known_actors() {
    let mut c = Conversation::default();
    c.send("Léa apporte le gâteau et Paco prend les assiettes.");
    c.checked_edges(2);
    c.send("Léa et Paco ont échangé leurs vélos.");
    assert!(c.send("Qui apporte le gâteau ?").contains("léa"));
    let mut other = Conversation(c.0.clone());
    c.send("J’ai croisé un chat. Léa et Paco ont échangé leurs tâches.");
    c.checked_edges(2);
    assert!(c.send("Qui apporte le gâteau ?").contains("paco"));
    assert!(
        c.send("Et avant, qui prenait les assiettes ?")
            .contains("paco")
    );
    let ask = other.send("Finalement c’est Nora qui s’en charge.");
    assert!(ask.contains('?') && ask.contains("gâteau") && ask.contains("assiettes"));
    other.send("Merci !");
    assert!(other.send("Les assiettes.").contains("nora"));
    assert!(other.send("Qui apporte le gâteau ?").contains("léa"));
}

#[test]
fn a_conjecture_never_wins_an_edit() {
    let mut c = Conversation::default();
    c.send("L’aller a pris 12 minutes et le retour 27 minutes. Quel trajet a été le plus long ?");
    assert!(c.0["text"].as_str().unwrap().contains("retour"));
    for text in [
        "On m’a dit que le retour a pris 14 minutes.",
        "Si le retour prend 16 minutes ?",
        "Exemple : le retour prend 23 minutes.",
    ] {
        c.send(text);
        assert!(
            c.0["world"]["projection"]["edges"]
                .as_array()
                .is_none_or(Vec::is_empty)
        );
    }
    assert!(c.send("Et en tout ?").contains("39 min"));
}

#[test]
fn two_correlated_edits_stay_together_until_a_later_constraint() {
    let mut c = Conversation::default();
    c.send("L’aller a pris 11 minutes et le retour 25 minutes.");
    c.send("Je corrige, 17 minutes, 20 minutes.");
    let options = c.0["world"]["projection"]["options"].as_array().unwrap();
    assert_eq!(options.len(), 2);
    assert!(
        options
            .iter()
            .all(|world| world.as_array().unwrap().len() == 2)
    );
    assert!(c.send("Combien de temps en tout ?").contains("37 min"));
    assert!(c.send("Et l’aller ?").contains('?'));
    c.send("Merci.");
    c.send("Le retour, 17 minutes.");
    let edges = c.checked_edges(2);
    assert!(edges.iter().all(|e| e["source"].is_string()));
    assert!(c.send("Et l’aller ?").contains("20 min"));
    assert!(c.send("Le retour avant ?").contains("25 min"));
}

#[test]
fn an_answered_social_question_does_not_restart_the_same_topic() {
    let mut c = Conversation::default();
    for text in [
        "Salut",
        "Ça va et toi ?",
        "Je viens de commencer un nouveau boulot et je suis un peu stressé.",
        "Surtout le matin, je dois parler devant les collègues.",
    ] {
        c.send(text);
    }
    let fear = c.send("J’ai peur de perdre mes mots.");
    assert!(fear.contains("perdre tes mots") && !fear.contains("le plus"));
    assert_eq!(c.0["self"]["observations"], 0);
}

#[test]
fn composition_does_not_imply_sending_or_claim_external_action() {
    let mut c = Conversation::default();
    c.send("Je suis super contente, j’ai réussi mon permis hier !");
    c.send("Ma cousine m’a aidée à réviser pendant des semaines.");
    let reply = c.send("Je voudrais la remercier, tu m’aides à trouver les mots ?");
    assert!(reply.contains("merci") && reply.contains("réviser"));
    assert_eq!(c.0["world"]["authority"], false);
    assert_eq!(c.0["world"]["writes"], 0);
    assert!(
        c.0["world"]["projection"]["dependencies"]
            .as_array()
            .unwrap()
            .len()
            == 1
    );
    assert!(
        !c.send("Tu peux lui envoyer le message ?")
            .contains("envoyé")
    );
}

#[test]
fn anchors_separate_two_journeys_and_two_products() {
    let mut c = Conversation::default();
    c.send("Pour Lille, l’aller a pris 19 minutes et le retour 23 minutes.");
    c.send("À Nancy, l’aller a pris 7 minutes et le retour 8 minutes.");
    assert!(
        c.send("Combien de temps en tout pour Lille ?")
            .contains("42 min")
    );
    assert!(c.send("Et le retour de Lille ?").contains("23 min"));
    assert!(c.send("Et pour Nancy en tout ?").contains("15 min"));
    assert!(c.send("Et combien de temps en tout ?").contains('?'));
    let mut c = Conversation::default();
    c.send("J’ai quatre cartons avec cinq livres par carton.");
    c.send("J’ai aussi deux cartons avec trois disques par carton.");
    assert!(c.send("Combien de livres en tout ?").contains("20 livres"));
    assert!(c.send("Combien de disques en tout ?").contains("6 disques"));
}

#[test]
fn anchors_protect_version_and_source_and_compose_disjoint_predicates() {
    let mut c = Conversation::default();
    c.send("L’aller a pris 13 minutes et le retour 18 minutes. Adèle apporte le pain et Marc prend les couverts.");
    c.checked_edges(4);
    assert!(c.send("Qui apporte le pain ?").contains("adèle"));
    c.send("Dans son roman, l’aller a pris 28 minutes et le retour 42 minutes.");
    assert!(c.send("Combien de temps en tout ?").contains("31 min"));
    c.send("J’ai vérifié, le retour a pris 22 minutes au lieu de 40.");
    assert!(c.send("Et le retour ?").contains("18 min"));
    assert!(c.send("Qui prend les couverts ?").contains("marc"));
}

#[test]
fn anchors_confirming_a_field_selects_the_whole_correlated_branch() {
    let mut c = Conversation::default();
    c.send("L’aller a pris 9 minutes et le retour 22 minutes.");
    c.send("Je rectifie, 12 minutes, 27 minutes.");
    c.send("Je confirme le retour à 12 minutes.");
    c.checked_edges(2);
    assert!(c.send("En tout ?").contains("39 min"));
    assert!(c.send("Et l’aller ?").contains("27 min"));
}
