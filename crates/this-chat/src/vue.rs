//! Le composant : un chat sur toute la hauteur de son conteneur.
//!
//! ```text
//! ┌ en-tête : titre, sous-titre, actions de l'hôte ┐
//! │ sous l'en-tête : ce que l'hôte y pose (réglages) │
//! ├ fil : défile seul, reste collé en bas pendant le flux ┤
//! │ état : ce que l'agent fait, mesures du run        │
//! │ file : les messages qui attendent, retirables     │
//! └ composeur : le champ, Envoyer / Arrêter           ┘
//! ```
//!
//! Le fil est une vue `this-ui` (brique `message`) : chaque bulle est sa propre zone
//! réactive, un morceau de texte ne redessine que la bulle en cours.

use crate::fil::Fil;
use leptos::prelude::*;
use std::sync::Arc;
use this_descriptor::ModuleDescriptor;
use this_ui::design::{Taille, Variante, classes_bouton};
use this_ui::views::{Feed, Intent, Snapshot, ViewBody};

/// Comment dire un appel d'outil à la personne : (nom, entrée JSON) → libellé.
pub type LibelleOutil = Arc<dyn Fn(&str, &str) -> String + Send + Sync>;

const DESCRIPTEUR: &str = r#"{
  "format": 1,
  "name": "this_chat",
  "version": "0.1.0",
  "entities": [
    { "name": "message", "plural": "messages", "kind": "data", "fields": [
      { "name": "role", "ty": { "enum": { "name": "role", "variants": ["utilisateur", "agent", "module"] } } },
      { "name": "contenu", "ty": "text" },
      { "name": "etat", "ty": { "enum": { "name": "etat", "variants": ["en_cours", "fini", "refus"] } } },
      { "name": "journal", "ty": "json" },
      { "name": "duree", "ty": "i64" }
    ] }
  ],
  "links": [],
  "actions": [],
  "views": [
    { "name": "fil", "surface": "chat",
      "root": { "type": "leaf", "brick": { "type": "message", "entity": "message", "markdown": true, "page_size": 60 } } }
  ]
}"#;

/// Le module du fil : l'entité `message` et sa vue, au contrat de `this-ui`.
pub fn descripteur() -> ModuleDescriptor {
    ModuleDescriptor::from_json(DESCRIPTEUR).expect("le descripteur du chat est valide")
}

/// La feuille du composant. À injecter après `this_ui::design::CSS` et `this_ui::views::css()`.
pub const CSS: &str = r#"
.tc-chat { display: flex; flex-direction: column; min-height: 0; height: 100%; }
.tc-entete { flex: none; display: flex; flex-wrap: wrap; gap: 4px 12px; align-items: center;
  padding: 10px 16px; border-bottom: 1px solid var(--vw-line, rgba(127,127,127,.3)); }
/* Le titre et les actions sur une ligne ; le sous-titre dessous, sur toute la largeur, en une
   ligne coupée : il ne se replie jamais dans une colonne étroite à côté des actions. */
.tc-entete-texte { display: contents; }
.tc-titre { flex: 1 1 auto; min-width: 0; font-size: 16px; font-weight: 700; margin: 0;
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.tc-actions { flex: 0 1 auto; display: flex; gap: 4px; flex-wrap: wrap; justify-content: flex-end; margin-left: auto; }
.tc-sous-titre { order: 3; flex: 1 0 100%; min-width: 0; font-size: 12px; color: var(--vw-muted, #888); margin: 0;
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-variant-numeric: tabular-nums; }
.tc-sous-entete { flex: none; }
.tc-fil { flex: 1 1 auto; min-height: 0; overflow-y: auto; overscroll-behavior: contain; padding: 12px 16px; }
.tc-vide { display: grid; gap: 12px; align-content: center; min-height: 100%; color: var(--vw-muted, #888); }
.tc-etat { flex: none; display: flex; gap: 8px; align-items: baseline; justify-content: space-between;
  padding: 4px 16px; min-height: 24px; font-size: 13px; color: var(--vw-muted, #888); font-variant-numeric: tabular-nums; }
.tc-phase { color: var(--vw-accent, #6b5cff); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
.tc-mesure { flex: none; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 60%; }
.tc-file { flex: none; margin: 0 16px 8px; padding: 8px 12px; border-radius: 10px;
  border: 1px dashed var(--vw-line-forte, rgba(127,127,127,.6)); display: grid; gap: 4px; font-size: 13px; }
.tc-file-titre { color: var(--vw-muted, #888); font-weight: 650; }
.tc-file ul { display: grid; gap: 4px; margin: 0; padding: 0; list-style: none; }
.tc-file li { display: flex; gap: 8px; align-items: center; justify-content: space-between; }
.tc-file li span { overflow-wrap: anywhere; min-width: 0; }
.tc-composeur { flex: none; display: grid; gap: 8px; padding: 12px 16px 16px;
  border-top: 1px solid var(--vw-line, rgba(127,127,127,.3)); }
.tc-champ { box-sizing: border-box; width: 100%; min-height: 72px; max-height: 40vh; padding: 12px; resize: vertical;
  font: inherit; line-height: 1.5; color: var(--vw-ink, inherit); background: var(--vw-surface-2, transparent);
  border: 1px solid var(--vw-line-forte, rgba(127,127,127,.6)); border-radius: 10px; }
.tc-champ:focus { outline: 2px solid var(--vw-accent, #6b5cff); outline-offset: 1px; }
.tc-pied { display: flex; gap: 8px; align-items: center; justify-content: space-between; flex-wrap: wrap; }
.tc-pied-hote { min-width: 0; font-size: 13px; color: var(--vw-muted, #888); }
.tc-envoi { display: flex; gap: 8px; margin-left: auto; }
"#;

fn nom_brut(nom: &str, _: &str) -> String {
    nom.to_owned()
}

/// Un chat complet, sur toute la hauteur de son conteneur.
///
/// Le composant rend `fil` et remonte les gestes ; il n'envoie rien lui-même.
#[component]
pub fn Chat(
    /// Le fil, nourri par l'hôte (`Fil::recevoir`, `Fil::poser`).
    fil: RwSignal<Fil>,
    /// La personne envoie un message (jamais vide). Pendant un run, l'hôte le met en file.
    #[prop(into)]
    on_send: Callback<String>,
    /// La personne arrête le run. Absent : pas de bouton.
    #[prop(optional, into)]
    on_stop: Option<Callback<()>>,
    /// La personne retire un message de la file. Absent : la file se lit, sans bouton.
    #[prop(optional, into)]
    on_retirer: Option<Callback<u64>>,
    /// Faux : le composeur n'envoie pas (hors ligne, pas de droit).
    #[prop(into, default = Signal::stored(true))]
    peut_envoyer: Signal<bool>,
    #[prop(into, default = Signal::stored(String::new()))] titre: Signal<String>,
    #[prop(into, default = Signal::stored(String::new()))] sous_titre: Signal<String>,
    /// L'invitation du champ.
    #[prop(into, default = Signal::stored("Écris un message…".to_owned()))]
    invite: Signal<String>,
    /// Le libellé du bouton d'envoi hors run (« Envoyer »).
    #[prop(into, default = Signal::stored("Envoyer".to_owned()))]
    envoi: Signal<String>,
    /// Comment dire un outil ; absent, son nom.
    #[prop(optional)]
    libelle: Option<LibelleOutil>,
    /// Le texte du champ, si l'hôte veut le préremplir ou le lire.
    #[prop(optional)]
    brouillon: Option<RwSignal<String>>,
    /// Les actions de l'hôte, à droite de l'en-tête.
    #[prop(optional, into)]
    actions: ViewFn,
    /// Ce que l'hôte pose sous l'en-tête (un panneau de réglages).
    #[prop(optional, into)]
    sous_entete: ViewFn,
    /// Ce qui se voit tant que le fil est vide.
    #[prop(optional, into)]
    vide: ViewFn,
    /// Ce que l'hôte pose à gauche du bouton d'envoi (une case, une aide).
    #[prop(optional, into)]
    pied: ViewFn,
) -> impl IntoView {
    let brouillon = brouillon.unwrap_or_else(|| RwSignal::new(String::new()));
    let libelle: LibelleOutil = libelle.unwrap_or_else(|| Arc::new(nom_brut));
    let en_cours = Memo::new(move |_| fil.with(Fil::en_cours));
    let est_vide = Memo::new(move |_| fil.with(Fil::est_vide));
    let donnees = {
        let libelle = libelle.clone();
        Signal::derive(move || {
            let lignes = fil.with(|f| f.lignes(&|nom, entree| libelle(nom, entree)));
            let mut instantane = Snapshot::new().with("message", Feed::Ready(lignes));
            instantane.online = true;
            instantane
        })
    };
    let phase = {
        let libelle = libelle.clone();
        Memo::new(move |_| fil.with(|f| f.phase(&|nom, entree| libelle(nom, entree))))
    };
    let mesure = Memo::new(move |_| fil.with(Fil::mesure));
    let file = Memo::new(move |_| fil.with(|f| f.file.clone()));

    let envoyer = move || {
        let texte = brouillon.get_untracked();
        if texte.trim().is_empty() || !peut_envoyer.get_untracked() {
            return;
        }
        brouillon.set(String::new());
        on_send.run(texte.trim().to_owned());
    };
    let soumettre = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        envoyer();
    };
    // Comme un chat : Entrée envoie, Maj+Entrée va à la ligne.
    let au_clavier = move |ev: web_sys::KeyboardEvent| {
        if ev.key() == "Enter" && !ev.shift_key() && !ev.is_composing() {
            ev.prevent_default();
            envoyer();
        }
    };
    let muet =
        Signal::derive(move || !peut_envoyer.get() || brouillon.with(|b| b.trim().is_empty()));

    // Le fil reste collé en bas pendant le flux, sauf si la personne est remontée lire.
    let zone = NodeRef::<leptos::html::Div>::new();
    let colle = StoredValue::new(true);
    let au_defilement = move |_| {
        if let Some(el) = zone.get_untracked() {
            colle.set_value(el.scroll_height() - el.scroll_top() - el.client_height() < 96);
        }
    };
    Effect::new(move |_| {
        fil.track();
        if colle.get_value()
            && let Some(el) = zone.get_untracked()
        {
            el.set_scroll_top(el.scroll_height());
        }
    });

    let module = descripteur();
    let vue = module.views[0].clone();
    let jamais = Callback::new(|_: Intent| {});
    let occupe = move || en_cours.get().then_some("true");

    view! {
        <section class="tc-chat" aria-label="Conversation">
            <header class="tc-entete">
                <div class="tc-entete-texte">
                    {move || { let t = titre.get(); (!t.is_empty()).then(|| view! { <h2 class="tc-titre">{t}</h2> }) }}
                    {move || { let s = sous_titre.get(); (!s.is_empty()).then(|| { let entier = s.clone(); view! { <p class="tc-sous-titre" title=entier>{s}</p> } }) }}
                </div>
                <div class="tc-actions">
                    {move || (en_cours.get() && on_stop.is_some()).then(|| view! {
                        <button type="button" class=classes_bouton(Variante::Defaut, Taille::Moyen)
                            on:click=move |_| if let Some(stop) = on_stop { stop.run(()) }>"Arrêter"</button>
                    })}
                    {actions.run()}
                </div>
            </header>
            <div class="tc-sous-entete">{sous_entete.run()}</div>

            <div class="tc-fil" node_ref=zone on:scroll=au_defilement aria-busy=occupe>
                <Show when=move || !est_vide.get() fallback=move || view! { <div class="tc-vide">{vide.run()}</div> }>
                    <ViewBody descriptor=module.clone() view=vue.clone() surface=this_descriptor::Surface::Chat data=donnees on_intent=jamais />
                </Show>
            </div>

            <div class="tc-etat" role="status" aria-live="polite">
                <span class="tc-phase">{move || phase.get().unwrap_or_default()}</span>
                <span class="tc-mesure">{move || mesure.get()}</span>
            </div>

            {move || {
                let attente = file.get();
                (!attente.is_empty()).then(|| view! {
                    <div class="tc-file" aria-label="Messages en attente">
                        <span class="tc-file-titre">"En attente du tour suivant"</span>
                        <ul>
                            {attente.into_iter().map(|m| {
                                let id = m.id;
                                view! {
                                    <li>
                                        <span>{m.texte}</span>
                                        {on_retirer.map(|retirer| view! {
                                            <button type="button" class=classes_bouton(Variante::Fantome, Taille::Moyen)
                                                aria-label="Retirer ce message" on:click=move |_| retirer.run(id)>"Retirer"</button>
                                        })}
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    </div>
                })
            }}

            <form class="tc-composeur" on:submit=soumettre>
                <textarea class="tc-champ" maxlength="4000" aria-label=move || invite.get() placeholder=move || invite.get()
                    prop:value=move || brouillon.get()
                    on:input=move |ev| brouillon.set(event_target_value(&ev))
                    on:keydown=au_clavier></textarea>
                <div class="tc-pied">
                    <div class="tc-pied-hote">{pied.run()}</div>
                    <div class="tc-envoi">
                        <button type="submit" class=classes_bouton(Variante::Primaire, Taille::Moyen) disabled=move || muet.get()>
                            {move || if en_cours.get() { "Ajouter à la file".to_owned() } else { envoi.get() }}
                        </button>
                    </div>
                </div>
            </form>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rendu(preparer: impl FnOnce(&mut Fil)) -> String {
        let _ = any_spawner::Executor::init_futures_executor();
        let owner = Owner::new();
        owner.with(|| {
            let mut depart = Fil::new();
            preparer(&mut depart);
            let fil = RwSignal::new(depart);
            let libelle: LibelleOutil = Arc::new(|nom, _| format!("Outil {nom}"));
            view! {
                <Chat fil=fil on_send=Callback::new(|_: String| {}) on_stop=Callback::new(|_: ()| {}) on_retirer=Callback::new(|_: u64| {})
                    titre="Harnais" sous_titre="Modèle qwen" libelle=libelle
                    vide=|| view! { <p>"Décris ce que tu veux."</p> }
                    actions=|| view! { <button type="button">"Réglages"</button> } />
            }
            .to_html()
        })
    }

    #[test]
    fn le_descripteur_du_fil_est_valide() {
        let module = descripteur();
        assert_eq!(module.views.len(), 1);
        assert_eq!(module.views[0].name, "fil");
    }

    #[test]
    fn un_fil_vide_montre_l_invitation_de_l_hote_et_le_composeur() {
        let h = rendu(|_| {});
        for attendu in [
            "Harnais",
            "Modèle qwen",
            "Décris ce que tu veux.",
            ">Réglages<",
            "tc-champ",
            "Envoyer",
            "disabled",
        ] {
            assert!(h.contains(attendu), "{attendu}\n{h}");
        }
        assert!(!h.contains(">Arrêter<") && !h.contains("tc-file-titre"));
    }

    #[test]
    fn un_run_montre_les_bulles_le_journal_l_etat_la_file_et_l_arret() {
        let h = rendu(|fil| {
            for e in [
                json!({"t": "personne", "texte": "Ajoute une tour"}),
                json!({"t": "tour", "n": 1}),
                json!({"t": "outil", "id": "a", "nom": "game_read", "entree": "{}"}),
                json!({"t": "resultat", "id": "a", "nom": "game_read", "texte": "révision 1", "refuse": false, "echec": false, "inchange": false, "ms": 4}),
                json!({"t": "outil", "id": "b", "nom": "game_edit", "entree": "{}"}),
                json!({"t": "modele", "nom": "qwen"}),
                json!({"t": "file", "messages": [{"id": 3, "texte": "et un pont"}]}),
            ] {
                fil.recevoir(&e);
            }
        });
        for attendu in [
            "Ajoute une tour",
            "Outil game_read",
            "Outil game_edit…",
            "tour 1 · qwen",
            ">Arrêter<",
            "En attente du tour suivant",
            "et un pont",
            ">Retirer<",
            "Ajouter à la file",
        ] {
            assert!(h.contains(attendu), "{attendu}\n{h}");
        }
    }

    #[test]
    fn une_reponse_est_rendue_en_markdown_passif() {
        let h = rendu(|fil| {
            fil.recevoir(&json!({"t": "personne", "texte": "x"}));
            fil.recevoir(&json!({"t": "arret", "raison": "termine", "phrase": "terminé", "texte": "Voilà **la tour** <script>alert(1)</script>", "tours": 1, "ms": 900}));
        });
        assert!(h.contains("<strong>la tour</strong>"), "{h}");
        assert!(!h.contains("<script>alert"));
        assert!(!h.contains(">Arrêter<"), "le run est fini");
    }
}
