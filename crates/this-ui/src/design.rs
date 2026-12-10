//! # Les primitives du design system
//!
//! Chaque primitive correspond à une section de `style.css` **du même nom** : la structure
//! du code et celle de la feuille se répondent, et un composant se cherche comme il se lit.
//!
//! La feuille des briques `.vw-*` est [`CSS`] (`design.css`) ; chaque brique a son exemple
//! dans `examples/briques.rs`.
//!
//! Les tons sont un [`Tone`] typé, pas une chaîne : `Tone::Dangr` ne compile pas, alors
//! qu'une classe `"dangre"` produisait silencieusement un badge sans couleur.

use leptos::prelude::*;

/// La feuille des briques. La feuille des vues la contient déjà ; une app qui pose des
/// briques hors d'un écran de module l'injecte une fois à sa racine.
pub const CSS: &str = include_str!("design.css");

/// Toutes les classes que [`CSS`] a le droit de dessiner.
pub const CLASSES: &[&str] = &[
    "vw-bouton",
    "vw-bouton--primaire",
    "vw-bouton--fantome",
    "vw-bouton--danger",
    "vw-bouton--icone",
    "vw-bouton--petit",
    "vw-bouton--grand",
    "vw-pastille",
    "vw-pastille--ok",
    "vw-pastille--attente",
    "vw-pastille--ko",
    "vw-pastille--info",
    "vw-pastille--nue",
    "vw-avis",
    "vw-avis-icone",
    "vw-avis-texte",
    "vw-avis--ok",
    "vw-avis--attente",
    "vw-avis--ko",
    "vw-toast",
    "vw-toast-texte",
    "vw-champ",
    "vw-champ-label",
    "vw-champ-saisie",
    "vw-champ-erreur",
    "vw-champ-aide",
    "vw-champ--focus",
    "vw-champ--ko",
    "vw-interrupteur",
    "vw-segment",
    "vw-segment-choix",
    "vw-groupe",
    "vw-groupe-titre",
    "vw-groupe-lignes",
    "vw-ligne",
    "vw-ligne-icone",
    "vw-ligne-texte",
    "vw-ligne-titre",
    "vw-ligne-sous",
    "vw-ligne-fin",
    "vw-etape",
    "vw-etape-point",
    "vw-etape-nom",
    "vw-etape-etat",
    "vw-etape-duree",
    "vw-etape--cours",
    "vw-etape--attente",
    "vw-etape--ko",
    "vw-tuile",
    "vw-tuile-libelle",
    "vw-tuile-valeur",
    "vw-squelette",
    "vw-squelette-ligne",
    "vw-vide",
    "vw-vide-icone",
    "vw-vide-phrase",
    "vw-voile",
    "vw-feuille",
    "vw-feuille-tete",
    "vw-feuille-titre",
    "vw-feuille-pied",
];

/// L'intention d'un élément coloré. La couleur ne porte jamais l'information seule : elle
/// double toujours un point et un texte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Warn,
    Danger,
    Info,
    Muted,
}

impl Tone {
    /// Classe CSS (`badge ok`, `dot danger`, …).
    pub fn class(self) -> &'static str {
        match self {
            Tone::Ok => "ok",
            Tone::Warn => "warn",
            Tone::Danger => "danger",
            Tone::Info => "info",
            Tone::Muted => "muted",
        }
    }

    /// Le suffixe des briques `.vw-*` (`vw-pastille--ok`, `vw-avis--ko`…).
    pub fn suffixe(self) -> &'static str {
        match self {
            Tone::Ok => "ok",
            Tone::Warn => "attente",
            Tone::Danger => "ko",
            Tone::Info => "info",
            Tone::Muted => "nue",
        }
    }
}

/// Une pastille d'état : point + texte, jamais la couleur seule.
pub fn badge(text: impl Into<String>, tone: Tone) -> AnyView {
    view! {
        <span class=format!("badge {}", tone.class())>
            <span class="dot"></span>
            {text.into()}
        </span>
    }
    .into_any()
}

/// Une jauge de 0 à `max`, dont le ton suit le niveau.
///
/// Le seuil « bas » est un paramètre : un stock de 5 n'a pas la même urgence selon l'entité.
pub fn meter(value: f64, max: f64, low: f64) -> AnyView {
    let pct = if max > 0.0 {
        (value / max * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let tone = if value <= 0.0 {
        Tone::Danger
    } else if value <= low {
        Tone::Warn
    } else {
        Tone::Ok
    };
    view! {
        <span class=format!("meter-row {}", tone.class())>
            <span class="meter">
                <span class="meter-fill" style=format!("width:{pct:.1}%")></span>
            </span>
            <span class="meter-value">{crate::model::count(value)}</span>
        </span>
    }
    .into_any()
}

/// Une tuile d'indicateur : libellé, valeur, précision.
pub fn kpi(label: &str, value: String, hint: String) -> AnyView {
    view! {
        <div class="kpi">
            <span class="kpi-label">{label.to_string()}</span>
            <strong class="kpi-value">{value}</strong>
            <span class="kpi-hint">{hint}</span>
        </div>
    }
    .into_any()
}

/// Une section vide : on dit ce qui manque, pas seulement qu'il n'y a rien.
pub fn empty(message: impl Into<String>) -> AnyView {
    view! { <p class="vw-empty">{message.into()}</p> }.into_any()
}

/// Les variantes d'un bouton. Un enum, pas une chaîne : `Btn::Primry` ne compile pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Btn {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

impl Btn {
    /// Classes CSS complètes (`vw-btn vw-btn--primary`, …).
    pub fn class(self) -> &'static str {
        match self {
            Btn::Primary => "vw-btn vw-btn--primary",
            Btn::Secondary => "vw-btn vw-btn--secondary",
            Btn::Ghost => "vw-btn vw-btn--ghost",
            Btn::Danger => "vw-btn vw-btn--danger",
        }
    }
}

/// Une cellule de liste : élément de tête, titre, sous-titre, éléments de queue.
/// À poser dans un conteneur `.vw-cells`.
pub fn row<L: IntoView, T: IntoView, S: IntoView, R: IntoView>(
    leading: L,
    titre: T,
    sous: S,
    trailing: R,
) -> AnyView {
    view! {
        <div class="vw-cell">
            <div class="vw-cell-leading">{leading}</div>
            <div class="vw-cell-main">
                <div class="vw-cell-title">{titre}</div>
                <div class="vw-cell-sub">{sous}</div>
            </div>
            <div class="vw-cell-trailing">{trailing}</div>
        </div>
    }
    .into_any()
}

/// Une section titrée.
pub fn section<T: IntoView>(titre: &str, contenu: T) -> AnyView {
    view! {
        <section class="vw-section">
            <h3 class="vw-section-title">{titre.to_string()}</h3>
            {contenu}
        </section>
    }
    .into_any()
}

/// L'allure d'un bouton. `Defaut` est le bouton à bordure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Variante {
    Primaire,
    #[default]
    Defaut,
    Fantome,
    Danger,
}

/// La taille d'un bouton. Sous un doigt, toutes font au moins 44 px.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Taille {
    Petit,
    #[default]
    Moyen,
    Grand,
}

/// Les classes d'un bouton `.vw-bouton`. (`.vw-btn` reste celui des écrans existants.)
pub fn classes_bouton(variante: Variante, taille: Taille) -> String {
    let mut classes = String::from("vw-bouton");
    match variante {
        Variante::Primaire => classes.push_str(" vw-bouton--primaire"),
        Variante::Fantome => classes.push_str(" vw-bouton--fantome"),
        Variante::Danger => classes.push_str(" vw-bouton--danger"),
        Variante::Defaut => {}
    }
    match taille {
        Taille::Petit => classes.push_str(" vw-bouton--petit"),
        Taille::Grand => classes.push_str(" vw-bouton--grand"),
        Taille::Moyen => {}
    }
    classes
}

/// Un bouton avec son libellé.
pub fn bouton(
    libelle: impl Into<String>,
    variante: Variante,
    taille: Taille,
    inactif: bool,
    au_clic: Callback<()>,
) -> AnyView {
    view! {
        <button type="button" class=classes_bouton(variante, taille) disabled=inactif
            on:click=move |_| au_clic.run(())>
            {libelle.into()}
        </button>
    }
    .into_any()
}

/// Un bouton réduit à son icône (SVG de confiance, écrit par l'app). `nom` est obligatoire :
/// c'est tout ce qu'un lecteur d'écran en dit.
pub fn bouton_icone(
    nom: impl Into<String>,
    svg: &'static str,
    variante: Variante,
    au_clic: Callback<()>,
) -> AnyView {
    let nom = nom.into();
    view! {
        <button type="button"
            class=format!("{} vw-bouton--icone", classes_bouton(variante, Taille::Moyen))
            aria-label=nom.clone() title=nom on:click=move |_| au_clic.run(())>
            <span aria-hidden="true" inner_html=svg></span>
        </button>
    }
    .into_any()
}

/// Un état en un mot.
pub fn pastille(texte: impl Into<String>, ton: Tone) -> AnyView {
    view! {
        <span class=format!("vw-pastille vw-pastille--{}", ton.suffixe())>{texte.into()}</span>
    }
    .into_any()
}

/// Un avis dans la page. Un échec est annoncé tout de suite (`alert`), le reste poliment.
pub fn avis(texte: impl Into<String>, ton: Tone) -> AnyView {
    let (variante, role) = match ton {
        Tone::Ok => (" vw-avis--ok", "status"),
        Tone::Warn => (" vw-avis--attente", "status"),
        Tone::Danger => (" vw-avis--ko", "alert"),
        Tone::Info | Tone::Muted => ("", "status"),
    };
    view! {
        <div class=format!("vw-avis{variante}") role=role>
            <span class="vw-avis-texte">{texte.into()}</span>
        </div>
    }
    .into_any()
}

/// Un avis flottant, avec au plus une action (« Annuler »). L'horloge reste à l'app.
pub fn toast(texte: impl Into<String>, action: Option<(String, Callback<()>)>) -> AnyView {
    view! {
        <div class="vw-toast" role="status" aria-live="polite">
            <span class="vw-toast-texte">{texte.into()}</span>
            {action.map(|(libelle, au_clic)| {
                bouton(libelle, Variante::Fantome, Taille::Petit, false, au_clic)
            })}
        </div>
    }
    .into_any()
}

/// Un champ de texte. `erreur` n'est montrée qu'une fois que la personne a saisi quelque
/// chose (`touche`) : jamais un champ rouge à vide. `id` doit être unique dans la page.
pub fn champ(
    id: impl Into<String>,
    libelle: impl Into<String>,
    valeur: RwSignal<String>,
    touche: RwSignal<bool>,
    erreur: Signal<Option<String>>,
) -> AnyView {
    let id = id.into();
    let id_erreur = format!("{id}-erreur");
    let visible = Signal::derive(move || erreur.get().filter(|_| touche.get()));
    let decrit = id_erreur.clone();
    view! {
        <div class=move || {
            if visible.get().is_some() { "vw-champ vw-champ--ko" } else { "vw-champ" }
        }>
            <label class="vw-champ-label" for=id.clone()>{libelle.into()}</label>
            <input class="vw-champ-saisie" id=id type="text"
                aria-invalid=move || visible.get().is_some().then_some("true")
                aria-describedby=move || visible.get().is_some().then(|| decrit.clone())
                prop:value=move || valeur.get()
                on:input=move |ev| {
                    touche.set(true);
                    valeur.set(event_target_value(&ev));
                } />
            {move || visible.get().map(|message| view! {
                <p class="vw-champ-erreur" id=id_erreur.clone()>{message}</p>
            })}
        </div>
    }
    .into_any()
}

/// Un réglage tout-ou-rien. `nom` est dit par le lecteur d'écran.
pub fn interrupteur(
    nom: impl Into<String>,
    actif: Signal<bool>,
    inactif: bool,
    au_changement: Callback<bool>,
) -> AnyView {
    view! {
        <button type="button" class="vw-interrupteur" role="switch" aria-label=nom.into()
            aria-checked=move || actif.get().to_string() disabled=inactif
            on:click=move |_| au_changement.run(!actif.get_untracked())>
        </button>
    }
    .into_any()
}

/// Le rang choisi après une touche, dans un groupe de `total` choix (les flèches bouclent).
pub fn rang_suivant(touche: &str, rang: usize, total: usize) -> Option<usize> {
    if total == 0 {
        return None;
    }
    match touche {
        "ArrowRight" | "ArrowDown" => Some((rang + 1) % total),
        "ArrowLeft" | "ArrowUp" => Some((rang + total - 1) % total),
        "Home" => Some(0),
        "End" => Some(total - 1),
        _ => None,
    }
}

/// Un choix parmi quelques-uns (délai, visibilité, thème). Les valeurs sont des couples
/// (valeur, libellé) ; les flèches changent le choix et le focus le suit.
pub fn segment(
    nom: impl Into<String>,
    choix: Vec<(String, String)>,
    retenu: Signal<String>,
    au_choix: Callback<String>,
) -> AnyView {
    let valeurs: Vec<String> = choix.iter().map(|(v, _)| v.clone()).collect();
    let total = valeurs.len();
    view! {
        <div class="vw-segment" role="radiogroup" aria-label=nom.into()>
            {choix.into_iter().enumerate().map(|(rang, (valeur, libelle))| {
                let valeurs = valeurs.clone();
                let choisie = valeur.clone();
                let au_clic = valeur.clone();
                let premiere = rang == 0;
                let tous = valeurs.clone();
                view! {
                    <button type="button" class="vw-segment-choix" role="radio"
                        aria-checked={
                            let valeur = valeur.clone();
                            move || (retenu.get() == valeur).to_string()
                        }
                        // Une seule entrée au clavier : le choix retenu (ou le premier).
                        tabindex=move || {
                            let courant = retenu.get();
                            let entree = courant == choisie
                                || (premiere && !tous.contains(&courant));
                            if entree { "0" } else { "-1" }
                        }
                        on:click=move |_| au_choix.run(au_clic.clone())
                        on:keydown=move |ev| {
                            if let Some(suivant) = rang_suivant(&ev.key(), rang, total) {
                                ev.prevent_default();
                                deplacer_focus(&ev, suivant);
                                au_choix.run(valeurs[suivant].clone());
                            }
                        }>
                        {libelle}
                    </button>
                }
            }).collect_view()}
        </div>
    }
    .into_any()
}

/// Donne le focus au `rang`-ième frère du bouton qui a reçu la touche.
fn deplacer_focus(ev: &web_sys::KeyboardEvent, rang: usize) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast;
        let frere = ev
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|e| e.parent_element())
            .and_then(|p| p.children().item(rang as u32))
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
        if let Some(frere) = frere {
            let _ = frere.focus();
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (ev, rang);
}

/// Un groupe de lignes de réglage, titré.
pub fn groupe<T: IntoView>(titre: impl Into<String>, lignes: T) -> AnyView {
    view! {
        <section class="vw-groupe">
            <h3 class="vw-groupe-titre">{titre.into()}</h3>
            <div class="vw-groupe-lignes">{lignes}</div>
        </section>
    }
    .into_any()
}

/// Une ligne de réglage : icône (SVG de confiance, ou rien), titre, précision, fin.
/// Avec `au_clic` la ligne entière est un bouton : `fin` ne doit alors rien contenir
/// de cliquable.
pub fn ligne<R: IntoView>(
    svg: Option<&'static str>,
    titre: impl Into<String>,
    sous: impl Into<String>,
    fin: R,
    au_clic: Option<Callback<()>>,
) -> AnyView {
    let sous = sous.into();
    let corps = view! {
        {svg.map(|svg| view! { <span class="vw-ligne-icone" aria-hidden="true" inner_html=svg></span> })}
        <span class="vw-ligne-texte">
            <span class="vw-ligne-titre">{titre.into()}</span>
            {(!sous.is_empty()).then(|| view! { <span class="vw-ligne-sous">{sous}</span> })}
        </span>
        <span class="vw-ligne-fin">{fin}</span>
    };
    match au_clic {
        Some(au_clic) => view! {
            <button type="button" class="vw-ligne" on:click=move |_| au_clic.run(())>{corps}</button>
        }
        .into_any(),
        None => view! { <div class="vw-ligne">{corps}</div> }.into_any(),
    }
}

/// L'état d'une étape d'outil.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Etape {
    Faite,
    Cours,
    Attente,
    Ko,
}

/// Une étape d'outil. `etat` dit l'issue en mots : la couleur ne la porte jamais seule.
pub fn etape(
    nom: impl Into<String>,
    etat: impl Into<String>,
    duree: Option<String>,
    issue: Etape,
) -> AnyView {
    let variante = match issue {
        Etape::Faite => "",
        Etape::Cours => " vw-etape--cours",
        Etape::Attente => " vw-etape--attente",
        Etape::Ko => " vw-etape--ko",
    };
    view! {
        <div class=format!("vw-etape{variante}")>
            <span class="vw-etape-point" aria-hidden="true"></span>
            <span class="vw-etape-nom">{nom.into()}</span>
            <span class="vw-etape-etat">{etat.into()}</span>
            {duree.map(|d| view! { <span class="vw-etape-duree">{d}</span> })}
        </div>
    }
    .into_any()
}

/// Un indicateur : libellé et valeur.
pub fn tuile(libelle: impl Into<String>, valeur: impl Into<String>) -> AnyView {
    view! {
        <div class="vw-tuile">
            <span class="vw-tuile-libelle">{libelle.into()}</span>
            <strong class="vw-tuile-valeur">{valeur.into()}</strong>
        </div>
    }
    .into_any()
}

/// La place d'un contenu qui arrive. `annonce` est dite au lecteur d'écran.
pub fn squelette(lignes: usize, annonce: impl Into<String>) -> AnyView {
    view! {
        <div class="vw-squelette" role="status" aria-label=annonce.into()>
            {(0..lignes.max(1))
                .map(|_| view! { <span class="vw-squelette-ligne" aria-hidden="true"></span> })
                .collect_view()}
        </div>
    }
    .into_any()
}

/// Rien à montrer : une icône, une phrase, au plus une action.
pub fn vide(
    svg: Option<&'static str>,
    phrase: impl Into<String>,
    action: Option<(String, Callback<()>)>,
) -> AnyView {
    view! {
        <div class="vw-vide">
            {svg.map(|svg| view! { <span class="vw-vide-icone" aria-hidden="true" inner_html=svg></span> })}
            <p class="vw-vide-phrase">{phrase.into()}</p>
            {action.map(|(libelle, au_clic)| {
                bouton(libelle, Variante::Primaire, Taille::Moyen, false, au_clic)
            })}
        </div>
    }
    .into_any()
}

/// Une feuille posée sur son voile (création, confirmation). C'est un `<dialog>` ouvert par
/// `showModal()` : le reste de la page devient inerte (ni clic, ni tabulation, ni lecteur
/// d'écran), Échap arrive à `cancel` où que soit le focus, et le focus revient d'où il venait.
/// L'app la monte quand elle l'ouvre et la retire quand `fermer` est appelé. `id` doit être
/// unique dans la page.
pub fn feuille<C: IntoView, P: IntoView>(
    id: impl Into<String>,
    titre: impl Into<String>,
    corps: C,
    pied: P,
    fermer: Callback<()>,
) -> AnyView {
    let id_titre = format!("{}-titre", id.into());
    let titre_de = id_titre.clone();
    let dialogue = NodeRef::<leptos::html::Dialog>::new();
    ouvrir_en_modal(dialogue);
    view! {
        <dialog node_ref=dialogue class="vw-voile" aria-labelledby=titre_de
            on:cancel=move |ev: web_sys::Event| {
                // Échap : c'est l'app qui ferme (elle retire la feuille), pas le navigateur.
                ev.prevent_default();
                fermer.run(());
            }
            on:click=move |ev| {
                // Seul un clic sur le voile lui-même ferme, pas un clic dans la feuille.
                if ev.target() == ev.current_target() {
                    fermer.run(());
                }
            }>
            <div class="vw-feuille">
                <header class="vw-feuille-tete">
                    <h2 class="vw-feuille-titre" id=id_titre>{titre.into()}</h2>
                    <button type="button" autofocus
                        class="vw-bouton vw-bouton--fantome vw-bouton--icone" aria-label="Fermer"
                        on:click=move |_| fermer.run(())>
                        <span aria-hidden="true">"✕"</span>
                    </button>
                </header>
                {corps}
                <footer class="vw-feuille-pied">{pied}</footer>
            </div>
        </dialog>
    }
    .into_any()
}

fn ouvrir_en_modal(dialogue: NodeRef<leptos::html::Dialog>) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast;
        let origine = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.active_element())
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
        Effect::new(move |_| {
            if let Some(d) = dialogue.get() {
                if !d.open() {
                    let _ = d.show_modal();
                }
            }
        });
        // `on_cleanup` exige `Send` : l'élément reste dans le magasin local du fil.
        let origine = StoredValue::new_local(origine);
        on_cleanup(move || {
            if let Some(origine) = origine.get_value() {
                let _ = origine.focus();
            }
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = dialogue;
}

#[cfg(test)]
mod tests;
