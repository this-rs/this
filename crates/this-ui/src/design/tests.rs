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
    assert_eq!(classes_bouton(Variante::Defaut, Taille::Moyen), "vw-bouton");
    assert_eq!(
        classes_bouton(Variante::Danger, Taille::Grand),
        "vw-bouton vw-bouton--danger vw-bouton--grand"
    );
    let html = rendu(|| bouton("Tester", Variante::Primaire, Taille::Petit, true, rien()));
    contient(
        &html,
        &[
            "<button type=\"button\"",
            "vw-bouton--primaire vw-bouton--petit",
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
            "vw-bouton--icone",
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
fn une_feuille_est_un_dialogue_modal_titre_et_fermable() {
    let html = rendu(|| feuille("f", "Ajouter", "corps", "pied", rien()));
    // Un <dialog> ouvert par showModal() : c'est lui qui rend le fond inerte et reçoit Échap.
    contient(
        &html,
        &[
            "<dialog",
            "class=\"vw-voile\"",
            "aria-labelledby=\"f-titre\"",
            "id=\"f-titre\"",
            "aria-label=\"Fermer\"",
            "autofocus",
        ],
    );
    let source = include_str!("../design.rs");
    assert!(
        source.contains("show_modal()"),
        "la feuille doit s'ouvrir en modal"
    );
    assert!(
        source.contains("on:cancel"),
        "Échap doit passer par `cancel`"
    );
    assert!(
        CSS.contains(".vw-voile[open] { display: flex;"),
        "un voile fermé reste caché"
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
        .split("\n.vw-bouton {")
        .nth(1)
        .and_then(|r| r.split('}').next())
        .unwrap_or_default();
    assert!(!base.contains("display"), "{base}");
}

/// Sans le CSS de commentaire : ce que la feuille DESSINE.
fn regles(css: &str) -> String {
    let mut sortie = String::new();
    let mut reste = css;
    while let Some(debut) = reste.find("/*") {
        sortie.push_str(&reste[..debut]);
        reste = reste[debut..]
            .split_once("*/")
            .map_or("", |(_, apres)| apres);
    }
    sortie + reste
}

/// Les écrans existants posent `.vw-btn` : la feuille des briques n'y touche pas, et la
/// feuille des vues garde son dessin d'avant (bordure, accent, danger plein).
#[test]
fn le_bouton_des_ecrans_existants_ne_change_pas() {
    assert!(
        !regles(CSS).contains(".vw-btn"),
        "design.css restyle .vw-btn"
    );
    let vues = &crate::views::CSS[..crate::views::CSS.len() - CSS.len()];
    for avant in [
        ".vw-btn { min-height: 44px; min-width: 44px; padding: 0 14px; border-radius: 10px;\n  border: 1px solid var(--vw-line, rgba(0,0,0,.16)); background: var(--vw-card, #fff);",
        ".vw-btn--primary { background: var(--vw-accent, #4f46e5); border-color: var(--vw-accent, #4f46e5); color: #fff; }",
        ".vw-btn--ghost { background: transparent; border-color: transparent;",
        ".vw-btn--danger { background: var(--vw-danger, #b91c1c); border-color: var(--vw-danger, #b91c1c); color: #fff; }",
    ] {
        assert!(vues.contains(avant), "rendu existant modifié : {avant}");
    }
}

/// Une app qui ne définit que les ANCIENNES variables (`--vw-card`, `--vw-accent`…) garde
/// un rendu cohérent : chaque nouvelle variable retombe d'abord sur son ancienne voisine,
/// jamais directement sur une couleur claire figée (blanc sur blanc sur un thème sombre).
#[test]
fn les_nouvelles_variables_retombent_sur_les_anciennes() {
    let css = regles(CSS);
    for (nouvelle, ancienne) in [
        ("--vw-accent-plein", "var(--vw-accent"),
        ("--vw-accent-encre", "var(--vw-accent"),
        ("--vw-accent-doux", "color-mix(in srgb, var(--vw-accent"),
        ("--vw-accent-ligne", "color-mix(in srgb, var(--vw-accent"),
        ("--vw-surface,", "var(--vw-card"),
        ("--vw-surface-2", "var(--vw-card"),
        ("--vw-surface-3", "var(--vw-"),
        ("--vw-line-forte", "var(--vw-line"),
        ("--vw-ink-2", "var(--vw-muted"),
    ] {
        let motif = format!("var({}", nouvelle.trim_end_matches(','));
        let mut vus = 0;
        for (i, _) in css.match_indices(&motif) {
            let apres = &css[i + motif.len()..];
            if nouvelle.ends_with(',') != apres.starts_with(',') && nouvelle.ends_with(',') {
                continue;
            }
            if !apres.starts_with(',') {
                continue;
            }
            vus += 1;
            assert!(
                apres[1..].trim_start().starts_with(ancienne),
                "{nouvelle} retombe sur autre chose que {ancienne} : {}",
                &apres[..apres.len().min(60)]
            );
        }
        assert!(vus > 0, "{nouvelle} jamais lue");
    }
}

fn luminance(hex: &str) -> f64 {
    let c = |i: usize| {
        let v = f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap()) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * c(1) + 0.7152 * c(3) + 0.0722 * c(5)
}

/// WCAG 1.4.11 : le contour d'un contrôle (champ, bouton, piste d'interrupteur) se voit à
/// 3:1 sur le fond clair de repli ; et le survol du primaire assombrit au lieu d'éclaircir.
#[test]
fn les_contours_et_le_primaire_restent_lisibles() {
    let contour = "#85858c";
    assert!(CSS.contains(&format!("var(--vw-line-forte, var(--vw-line, {contour}))")));
    let r = (luminance("#ffffff") + 0.05) / (luminance(contour) + 0.05);
    assert!(r >= 3.0, "contour de repli à {r:.2}:1");
    let survol = CSS
        .split(".vw-bouton.vw-bouton--primaire:hover {")
        .nth(1)
        .and_then(|r| r.split('}').next())
        .unwrap_or_default();
    assert!(
        survol.contains("#000") && !CSS.contains("brightness"),
        "{survol}"
    );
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
    for regle in [".vw-bouton {", ".vw-champ-saisie {", ".vw-segment-choix {"] {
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
