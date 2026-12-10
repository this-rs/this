//! Chaque brique : ses classes, ses rôles, ses noms accessibles.

use super::*;

fn rendu(vue: impl FnOnce() -> AnyView) -> String {
    let _ = any_spawner::Executor::init_futures_executor();
    let racine = Owner::new();
    racine.with(|| vue().to_html())
}

fn contient(html: &str, attendus: &[&str]) {
    for attendu in attendus {
        assert!(html.contains(attendu), "`{attendu}` absent de {html}");
    }
}

fn rien() -> Callback<()> {
    Callback::new(|()| {})
}

#[test]
fn bouton_a_ses_variantes_et_ses_tailles() {
    assert_eq!(classes_bouton(Variante::Defaut, Taille::Moyen), "vw-btn");
    assert_eq!(
        classes_bouton(Variante::Danger, Taille::Grand),
        "vw-btn vw-btn--danger vw-btn--grand"
    );
    let html = rendu(|| bouton("Tester", Variante::Primaire, Taille::Petit, true, rien()));
    contient(
        &html,
        &[
            "<button type=\"button\"",
            "vw-btn--primaire vw-btn--petit",
            "disabled",
            "Tester",
        ],
    );
}

#[test]
fn un_bouton_icone_a_un_nom() {
    let html = rendu(|| bouton_icone("Plus", "<svg></svg>", Variante::Fantome, rien()));
    contient(
        &html,
        &[
            "aria-label=\"Plus\"",
            "vw-btn--icone",
            "aria-hidden=\"true\"",
        ],
    );
}

#[test]
fn pastille_porte_son_ton() {
    for (ton, classe) in [
        (Tone::Ok, "vw-pastille--ok"),
        (Tone::Warn, "vw-pastille--attente"),
        (Tone::Danger, "vw-pastille--ko"),
        (Tone::Info, "vw-pastille--info"),
        (Tone::Muted, "vw-pastille--nue"),
    ] {
        contient(&rendu(move || pastille("Actif", ton)), &[classe, "Actif"]);
    }
}

#[test]
fn seul_un_echec_interrompt_le_lecteur_d_ecran() {
    contient(
        &rendu(|| avis("Clé refusée", Tone::Danger)),
        &["vw-avis--ko", "role=\"alert\""],
    );
    contient(
        &rendu(|| avis("Indexé", Tone::Info)),
        &["class=\"vw-avis\"", "role=\"status\""],
    );
}

#[test]
fn toast_annonce_et_propose_au_plus_une_action() {
    let html = rendu(|| toast("Clé rangée", Some(("Annuler".into(), rien()))));
    contient(
        &html,
        &["vw-toast", "role=\"status\"", "Clé rangée", "Annuler"],
    );
    assert!(!rendu(|| toast("Fait", None)).contains("<button"));
}

#[test]
fn un_champ_n_est_pas_rouge_avant_la_saisie() {
    let monte = |touche: bool| {
        rendu(move || {
            champ(
                "cle",
                "Clé",
                RwSignal::new(String::new()),
                RwSignal::new(touche),
                Signal::derive(|| Some("Il manque des caractères".to_string())),
            )
        })
    };
    let vierge = monte(false);
    assert!(!vierge.contains("vw-champ--ko"), "{vierge}");
    assert!(!vierge.contains("Il manque"), "{vierge}");
    contient(&vierge, &["for=\"cle\"", "id=\"cle\""]);
    contient(
        &monte(true),
        &[
            "vw-champ--ko",
            "aria-invalid=\"true\"",
            "aria-describedby=\"cle-erreur\"",
            "Il manque",
        ],
    );
}

#[test]
fn interrupteur_est_un_switch_nomme() {
    let html = rendu(|| {
        interrupteur(
            "Sons",
            Signal::derive(|| true),
            false,
            Callback::new(|_| {}),
        )
    });
    contient(
        &html,
        &[
            "role=\"switch\"",
            "aria-checked=\"true\"",
            "aria-label=\"Sons\"",
        ],
    );
}

#[test]
fn segment_est_un_groupe_radio_avec_une_seule_entree_clavier() {
    let html = rendu(|| {
        segment(
            "Thème",
            vec![
                ("sombre".into(), "Sombre".into()),
                ("clair".into(), "Clair".into()),
            ],
            Signal::derive(|| "clair".to_string()),
            Callback::new(|_| {}),
        )
    });
    contient(
        &html,
        &[
            "role=\"radiogroup\"",
            "role=\"radio\"",
            "aria-checked=\"true\"",
        ],
    );
    assert_eq!(html.matches("tabindex=\"0\"").count(), 1, "{html}");
}

#[test]
fn les_fleches_bouclent_dans_un_segment() {
    assert_eq!(rang_suivant("ArrowRight", 2, 3), Some(0));
    assert_eq!(rang_suivant("ArrowLeft", 0, 3), Some(2));
    assert_eq!(rang_suivant("End", 0, 3), Some(2));
    assert_eq!(rang_suivant("a", 0, 3), None);
    assert_eq!(rang_suivant("ArrowRight", 0, 0), None);
}

#[test]
fn une_ligne_cliquable_est_un_bouton_une_ligne_fixe_ne_l_est_pas() {
    let lien = rendu(|| ligne(None, "Appareils", "2 liés", "", Some(rien())));
    contient(
        &lien,
        &[
            "<button type=\"button\" class=\"vw-ligne\"",
            "Appareils",
            "2 liés",
        ],
    );
    let fixe = rendu(|| ligne(Some("<svg></svg>"), "Délai", "", "30 s", None));
    contient(&fixe, &["<div class=\"vw-ligne\"", "vw-ligne-icone"]);
    assert!(
        !fixe.contains("vw-ligne-sous") && !fixe.contains("<button"),
        "{fixe}"
    );
    contient(
        &rendu(|| groupe("Réglages", "x")),
        &["vw-groupe", "vw-groupe-titre", "Réglages"],
    );
}

#[test]
fn une_etape_dit_son_etat_en_mots() {
    let html = rendu(|| etape("web.chercher", "refusée", Some("1,4 s".into()), Etape::Ko));
    contient(&html, &["vw-etape--ko", "refusée", "web.chercher", "1,4 s"]);
    contient(
        &rendu(|| etape("a", "en cours", None, Etape::Cours)),
        &["vw-etape--cours"],
    );
    contient(
        &rendu(|| etape("a", "attend ton accord", None, Etape::Attente)),
        &["vw-etape--attente"],
    );
}

#[test]
fn tuile_squelette_et_vide() {
    contient(
        &rendu(|| tuile("Vectorisées", "64")),
        &["vw-tuile", "Vectorisées", "64"],
    );
    let attente = rendu(|| squelette(3, "Chargement"));
    assert_eq!(attente.matches("vw-squelette-ligne").count(), 3);
    contient(&attente, &["role=\"status\"", "aria-label=\"Chargement\""]);
    let html = rendu(|| vide(None, "Aucune capture", Some(("Capturer".into(), rien()))));
    contient(&html, &["vw-vide", "Aucune capture", "Capturer"]);
}

#[test]
fn une_feuille_est_un_dialogue_titre_et_fermable() {
    let html = rendu(|| feuille("f", "Ajouter", "corps", "pied", rien()));
    contient(
        &html,
        &[
            "vw-voile",
            "role=\"dialog\"",
            "aria-modal=\"true\"",
            "aria-labelledby=\"f-titre\"",
            "id=\"f-titre\"",
            "aria-label=\"Fermer\"",
        ],
    );
}

#[test]
fn chaque_classe_declaree_est_dessinee_et_la_feuille_des_vues_la_contient() {
    for classe in CLASSES {
        assert!(CSS.contains(&format!(".{classe}")), "{classe} sans style");
    }
    assert!(crate::views::CSS.ends_with(CSS));
}

#[test]
fn un_libelle_comprime_garde_son_ellipse() {
    let base = CSS
        .split("\n.vw-btn {")
        .nth(1)
        .and_then(|r| r.split('}').next())
        .unwrap_or_default();
    assert!(!base.contains("display"), "{base}");
}

#[test]
fn accessibilite_de_la_feuille() {
    for attendu in [
        "prefers-reduced-motion: reduce",
        "data-motion=\"off\"",
        "forced-colors: active",
        ":focus-visible",
    ] {
        assert!(CSS.contains(attendu), "{attendu}");
    }
    // Sous un doigt, tout ce qui se touche fait 44 px : les réductions sont réservées à la souris.
    for regle in [".vw-btn {", ".vw-champ-saisie {", ".vw-segment-choix {"] {
        let bloc = CSS
            .split(regle)
            .nth(1)
            .and_then(|r| r.split('}').next())
            .unwrap_or_default();
        assert!(bloc.contains("min-height: 44px"), "{regle} {bloc}");
    }
    assert!(
        CSS.contains(
            ".vw-interrupteur { position: relative; flex: none; width: 52px; height: 44px;"
        )
    );
}
