use super::*;

fn resolve(text: &str, prior: &[&str]) -> (Idea, String, Value) {
    let m = Memory::default();
    let v = View {
        now: Turn::new(text, "", ""),
        prior: prior
            .iter()
            .enumerate()
            .map(|(n, s)| Turn::new(s, &format!("episode-{n}"), ""))
            .collect(),
        memory: &m,
        formal: false,
    };
    let mut ideas = vec![];
    links::expand(&v, &mut ideas);
    expand(&v, &mut ideas);
    let (idea, proof) = choose::solve(&v, ideas).expect("provable discourse choice");
    let s = render(&v, &idea).unwrap_or_else(|| panic!("expected social reading {text} {idea:?}"));
    (idea, s, proof)
}

#[test]
fn competing_affects_and_temporal_closure() {
    let pending = "Je passe devant le jury demain.";
    let mixed = "Je suis heureuse et nerveuse à la fois.";
    let (i, _, trace) = resolve(mixed, &[pending]);
    assert_eq!(i.get("mixed"), Some("true"));
    assert_eq!(i.origin, Some(0));
    assert_eq!(
        trace["readings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["operation"] == "social_feeling")
            .count(),
        2
    );
    let (result, s, _) = resolve("J’ai été admise !", &[mixed, pending]);
    assert_eq!(result.get("phase"), Some("after"));
    assert!(s.contains("Bravo"));
    assert!(result.support.contains(&0) && result.support.contains(&1));
    let (after, _, _) = resolve("Je suis nerveuse.", &["J’ai été admise !", mixed, pending]);
    assert_eq!(
        after.origin, None,
        "the closed event cannot still be pending"
    );
}

#[test]
fn gratitude_modulates_but_does_not_replace_a_request() {
    let (i, s, _) = resolve("Merci, écoute-moi sans conseils.", &["Je suis triste."]);
    assert_eq!(i.get("style"), Some("listen"));
    assert!(s.contains("Avec plaisir") && s.contains("écoute"));
    assert_eq!(i.origin, Some(0));
    assert!(!s.contains('?'));
    let (leave, _, _) = resolve("Merci, je dois filer.", &[]);
    assert_eq!(leave.kind, "social_leave");
}

#[test]
fn draft_and_confirmation_use_different_authority() {
    let prompt = "Écris un texto pour prévenir Jade que je serai en retard.";
    let (draft, words, _) = resolve(prompt, &[]);
    assert_eq!(draft.mode, Mode::Propose);
    assert!(words.contains("Je serai en retard"));
    let (shorter, concise, _) = resolve("Plus court, merci.", &[prompt]);
    assert_eq!(shorter.origin, Some(0));
    assert!(concise.contains("Je serai en retard"));
    assert!(!concise.contains("Salut"));
    for request in [
        "Envoie-le à Jade.",
        "Tu l’as envoyé ?",
        "Est-ce qu’il a été envoyé ?",
    ] {
        let (i, s, _) = resolve(request, &[prompt]);
        assert_eq!(i.mode, Mode::Abstain);
        assert!(s.contains("aucune confirmation") || s.contains("ne peux pas"));
    }
}

#[test]
fn a_personal_state_is_neither_a_quote_nor_a_conjecture() {
    for s in [
        "Elle est nerveuse.",
        "Si je suis nerveuse, et alors ?",
        "Je ne suis pas contente.",
        "Il dit que je suis fatiguée.",
    ] {
        assert!(!account::expressive(&Turn::new(s, "", "")), "{s}");
    }
    let (_, s, _) = resolve("Je suis triste.", &["Je préfère parler sans questions."]);
    assert!(!s.contains('?'));
}

#[test]
fn no_fabricated_data_or_capabilities() {
    let (i, _, _) = resolve("Tu entends ce grincement ?", &[]);
    assert_eq!(i.mode, Mode::Abstain);
    assert_eq!(i.get("channel"), Some("sound"));
    let (i, s, _) = resolve("Aide-moi à écrire un courriel.", &[]);
    assert_eq!(i.mode, Mode::Ask);
    assert!(s.ends_with('?'));
}

#[test]
fn historical_mentions_cannot_issue_commands() {
    for s in [
        "Mon quartier s’appelle Le Port.",
        "Appelle-toi Sylvie.",
        "Appelle-moi Amel.",
        "Comment tu m’appelles ?",
        "Tu veux dire quoi ?",
        "Pourquoi j’ai laissé tomber cette idée ?",
        "Je t’ai demandé de laisser tomber ?",
        "J’avais demandé un message, tu te souviens ?",
        "Tu me lis le dernier message ?",
        "Il y a quelqu’un à la fenêtre ?",
    ] {
        let t = Turn::new(s, "", "");
        assert!(!guard(&t) && !message::request(&t) && !stopping(&t), "{s}")
    }
    assert!(stopping(&Turn::new("Bon, laisse tomber.", "", "")));
    assert!(presence(&Turn::new("Il y a quelqu’un ici ?", "", "")));
}

#[test]
fn a_personal_intention_can_become_a_draft_but_never_a_receipt() {
    let goal = "Je dois prévenir Maëlle que je rentre après minuit.";
    let (plan, s, _) = resolve(goal, &[]);
    assert_eq!(plan.kind, "social_contact_plan");
    assert!(s.ends_with('?') && !s.contains('«'));
    let call = "Tu pourrais l’appeler à ma place ?";
    let (limit, _, _) = resolve(call, &[goal]);
    assert_eq!(limit.get("event"), Some("call"));
    let draft = "Un texto, tu me le rédiges ?";
    let (words, s, _) = resolve(draft, &[call, goal]);
    assert_eq!(words.origin, Some(1));
    assert!(s.contains("Je rentre après minuit"));
    let sent = "C’est envoyé.";
    let (report, _, _) = resolve(sent, &[draft, call, goal]);
    assert_eq!(report.kind, "social_report");
    let (read, s, _) = resolve("Elle l’a lu ?", &[sent, draft, call, goal]);
    assert_eq!(read.origin, Some(0));
    assert_eq!(read.mode, Mode::Abstain);
    assert!(s.contains("confirmation de lecture"));
}

#[test]
fn encouragement_without_advice_is_compatible_with_listening() {
    let (i, s, proof) = resolve("Un mot d’encouragement sans conseils.", &[]);
    assert_eq!(i.get("style"), Some("encourage"));
    assert_eq!(i.get("no_advice"), Some("true"));
    assert!(!s.contains('?'));
    assert!(
        proof["readings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["roles"]["style"] == "listen")
    );
}
