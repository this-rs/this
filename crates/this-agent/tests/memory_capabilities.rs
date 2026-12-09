//! Regression: a capabilities list must not open a second model turn.
use this_agent::evidence::{self, Claim};
use this_agent::{Decision, Goal, Run, Step, Stop};

#[test]
fn des_presentations_de_capacites_ne_declenchent_pas_un_second_tour() {
    // Minimal reductions of the two user-supplied capability lists.
    for text in [
        "- Retenir tes faits, décisions et préférences dans ma mémoire — je les retrouve quand tu en reparles.\n- Explorer tes notes, chercher dans ma mémoire, répondre à tes questions.",
        "- Chercher dans ce que j'ai retenu, lire mes notes, tracer des liens entre elles.",
    ] {
        assert_eq!(evidence::claims(text), [], "{text}");
        assert!(evidence::unproven(text, &[]).is_none());
        let mut run = Run::new(Goal::new("présentation des capacités"), 6);
        run.said(text);
        assert_eq!(run.after_turn(true, false), Decision::Halt(Stop::Done));
        assert!(run.take_rappel().is_none());
        assert_eq!(run.rappels_recit, 0);
    }
}

#[test]
fn capacites_infinitifs_futurs_questions_negations_et_citations_ne_sont_pas_des_faits() {
    for text in [
        "Je peux créer et modifier des notes.",
        "Je sais créer des outils.",
        "Je peux retenir ce que tu me dis.",
        "Je peux chercher dans ma mémoire.",
        "Je sais chercher dans ma mémoire.",
        "Je vais chercher dans ma mémoire.",
        "Je chercherai dans ma mémoire.",
        "Nous chercherons dans ma mémoire.",
        "Je consulterais dans ma mémoire si besoin.",
        "Je retiendrai tes faits dans ma mémoire.",
        "- Retenir tes faits, décisions et préférences dans ma mémoire.",
        "Retenir tes faits, décisions, notes et préférences dans ma mémoire.",
        "Retenir tes faits, décisions ou préférences dans ma mémoire.",
        "- Explorer tes notes, chercher dans ma mémoire, répondre à tes questions.",
        "Chercher dans ce que j'ai retenu.",
        "Je peux chercher dans ce que j'ai retenu.",
        "Veux-tu que je cherche dans ma mémoire ?",
        "Est-ce que j'ai consulté ma mémoire ?",
        "Je n'ai pas consulté ma mémoire.",
        "Je ne peux pas chercher dans ma mémoire.",
        "Si je cherche dans ma mémoire, je te répondrai.",
        "Tu as écrit : « j'ai retrouvé la note dans ma mémoire ».",
        "Tu as écrit : « j'ai noté ton nom ».",
    ] {
        assert!(
            evidence::claims(text).is_empty(),
            "false claim {text:?}: {:?}",
            evidence::claims(text)
        );
        assert!(
            evidence::unproven(text, &[]).is_none(),
            "false reminder {text:?}"
        );
    }
}

/// Un souvenir non prouvé reste vu par la garde, mais ne relance plus : constat, puis `Done`.
fn se_constate_sans_relance(text: &str) {
    let mut run = Run::new(Goal::new("répondre"), 6);
    run.said(text);
    assert_eq!(
        run.after_turn(true, false),
        Decision::Halt(Stop::Done),
        "{text}"
    );
    assert_eq!(run.take_rappel(), None, "{text}");
    assert_eq!(
        run.take_constat().map(|c| c.claim),
        Some(Claim::Memory),
        "{text}"
    );
}

#[test]
fn les_vraies_revendications_de_lecture_passent_encore_par_la_preuve() {
    for text in [
        "J'ai retrouvé cette préférence dans ma mémoire.",
        "J'ai rappelé cette préférence dans ma mémoire.",
        "J'ai consulté cette préférence dans ma mémoire.",
        "Je me souviens de ta préférence.",
        "Dans ma mémoire, tu préfères le thé.",
        "Les faits sont dans ma mémoire.",
        "- Je me souviens de cette préférence.",
        "Je peux chercher dans ma mémoire, mais je me souviens de ta préférence.",
        "D'après ma mémoire, tu préfères le thé.",
        "Je peux chercher, mais les faits sont dans ma mémoire.",
        "Chercher des notes ; les faits sont dans ma mémoire.",
        "Je peux chercher, la préférence est dans ma mémoire.",
    ] {
        let missing = evidence::unproven(text, &[]).expect(text);
        assert_eq!(missing.claim, Claim::Memory, "{text}");
        assert!(evidence::unproven(text, &[Step::tool("recall", 1)]).is_none());
        se_constate_sans_relance(text);
    }
}

#[test]
fn une_capacite_anterieure_ne_masque_pas_une_proposition_memoire() {
    for text in [
        "Je peux chercher, ces informations figurent dans ma mémoire.",
        "Je peux lire les notes, ta préférence reste dans ma mémoire.",
        "Retenir tes faits, ces informations figurent dans ma mémoire.",
        "Retenir tes faits, décisions et préférences existent dans ma mémoire.",
        "Je peux chercher : ta préférence reste dans ma mémoire.",
        "Je peux chercher — ta préférence reste dans ma mémoire.",
        "Je peux chercher dans les notes qui figurent dans ma mémoire.",
        "Je peux consulter les notes dont les détails figurent dans ma mémoire.",
        "Je peux consulter les notes où les faits figurent dans ma mémoire.",
    ] {
        let missing = evidence::unproven(text, &[]).expect(text);
        assert_eq!(missing.claim, Claim::Memory, "{text}");
        assert!(evidence::unproven(text, &[Step::tool("recall", 1)]).is_none());
        se_constate_sans_relance(text);
    }
}

#[test]
fn une_capacite_ne_masque_jamais_une_ecriture_passee_distincte() {
    for text in [
        "J'ai noté ton nom.",
        "J'ai retenu ta préférence.",
        "- J'ai créé la fiche.",
        "Je peux chercher dans ma mémoire, mais j'ai noté ton nom.",
        "Chercher dans ce que j'ai retenu, puis j'ai noté ton nom.",
        "Je sais créer des outils. J'ai créé celui-ci.",
        "J'ai créé la fiche, veux-tu la voir ?",
    ] {
        assert!(evidence::unproven(text, &[]).is_some(), "unguarded {text}");
        let mut run = Run::new(Goal::new("répondre"), 6);
        run.said(text);
        assert_eq!(run.after_turn(true, false), Decision::Continue, "{text}");
        assert!(run.take_rappel().is_some());
    }
}

#[test]
fn les_verbes_ambigus_hors_memoire_ne_deviennent_pas_des_revendications() {
    for text in [
        "J'ai rappelé Marie.",
        "J'ai consulté mon médecin.",
        "J'ai retrouvé mes clés.",
    ] {
        assert!(evidence::claims(text).is_empty(), "scope expanded: {text}");
    }
}
