//! Copier le texte d'un message dans le presse-papiers.
//!
//! MESURÉ le 30/11/2026 dans Atelier : `copier_texte` y était défini et n'avait AUCUN
//! appelant — le bouton « copier une réponse » livré le 07/11/2026 avait disparu à une
//! fusion —, et le CSS interdisait la sélection (`body { user-select: none }`) en
//! n'exceptant que des classes mortes : aucun texte de message n'était copiable. Deux
//! moitiés du même geste manquaient.
//!
//! Pourquoi ici et pas dans l'hôte : copier du texte est une affaire de PAGE, pas de
//! domaine. Cette brique n'ouvre aucune connexion, n'écrit aucun stockage et n'appelle
//! aucune fonction native — elle use de l'API du navigateur, comme le focus ou le défilement.
//! Un hôte n'aurait rien de mieux à faire, et chaque hôte devrait le refaire.
//!
//! Ce que ça ne promet pas : sur une WebView sans `navigator.clipboard` (contexte non
//! sécurisé, moteur ancien), on retombe sur le champ hors écran et `execCommand("copy")`,
//! qui peut lui aussi être refusé. Le bouton le dit quand même « copié » — c'est un
//! mensonge possible, hérité du navigateur ; le seul remède serait de lire le
//! presse-papiers après coup, ce qu'aucune WebView ne permet sans autorisation.

use leptos::prelude::{RwSignal, Set};
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;

/// Combien de temps le bouton dit « copié ».
pub const CONFIRMATION_MS: i32 = 1_400;

/// Copie `texte`. L'API moderne d'abord ; à défaut, la vieille méthode du champ caché.
pub fn copier(texte: &str) {
    let Some(fenetre) = web_sys::window() else {
        return;
    };
    // On an insecure page or an older WebView, `navigator.clipboard` can be absent.
    // Calling the typed binding on `undefined` throws before a Promise even exists.
    let navigator = fenetre.navigator();
    let presse = js_sys::Reflect::get(navigator.as_ref(), &JsValue::from_str("clipboard"))
        .ok()
        .filter(|value| !value.is_null() && !value.is_undefined())
        .and_then(|clipboard| {
            let write = js_sys::Reflect::get(&clipboard, &JsValue::from_str("writeText"))
                .ok()?
                .dyn_into::<js_sys::Function>()
                .ok()?;
            write.call1(&clipboard, &JsValue::from_str(texte)).ok()
        })
        .and_then(|value| value.dyn_into::<js_sys::Promise>().ok());
    let Some(presse) = presse else {
        repli(texte);
        return;
    };
    let copie = texte.to_string();
    leptos::task::spawn_local(async move {
        if JsFuture::from(presse).await.is_ok() {
            return;
        }
        repli(&copie);
    });
}

/// Delegated click handler for the passive Markdown renderer's code-copy button.
///
/// Attach to a message-body container with `on:click:undelegated`, not the document.
/// (Global Tachys delegation does not simulate the current target.) Only our generated button is
/// recognized; raw model HTML never becomes DOM. Read `text_content`, not rendered HTML,
/// so code/backslashes are copied verbatim. This is a clipboard gesture, not a module
/// action, and it does not claim success when the browser denies clipboard access.
pub fn copy_code_block(event: web_sys::MouseEvent) {
    #[cfg(target_arch = "wasm32")]
    {
        if !event.is_trusted() {
            return;
        }
        let Some(target) = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        let Some(button) = target.closest(".vw-markdown-copy").ok().flatten() else {
            return;
        };
        let Some(block) = button.closest(".vw-markdown-code").ok().flatten() else {
            return;
        };
        let Some(root) = event
            .current_target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        if !root.contains(Some(&block)) {
            return;
        }
        let Some(code) = block.query_selector("pre > code").ok().flatten() else {
            return;
        };
        let Some(text) = code.text_content() else {
            return;
        };
        event.prevent_default();
        event.stop_propagation();
        copier(&text);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = event;
}

/// Remet `confirme` à faux après [`CONFIRMATION_MS`] : le retour visuel ne doit pas rester.
pub fn oublier_apres(confirme: RwSignal<bool>) {
    let Some(fenetre) = web_sys::window() else {
        return;
    };
    let rappel = wasm_bindgen::closure::Closure::once_into_js(move || confirme.set(false));
    let Some(fonction) = rappel.dyn_ref::<js_sys::Function>() else {
        return;
    };
    let _ =
        fenetre.set_timeout_with_callback_and_timeout_and_arguments_0(fonction, CONFIRMATION_MS);
}

/// Le repli : un champ hors écran, sélectionné, puis `execCommand("copy")` — appelé par
/// réflexion, parce que la méthode est dépréciée et peut manquer.
fn repli(texte: &str) {
    let Some(document) = web_sys::window().and_then(|fenetre| fenetre.document()) else {
        return;
    };
    let Some(corps) = document.body() else {
        return;
    };
    let Ok(champ) = document.create_element("textarea") else {
        return;
    };
    let _ = champ.set_attribute("style", "position:fixed;left:-9999px;top:0;opacity:0");
    let Some(zone) = champ.dyn_ref::<web_sys::HtmlTextAreaElement>() else {
        return;
    };
    zone.set_value(texte);
    let _ = corps.append_child(&champ);
    zone.select();
    let executer = js_sys::Reflect::get(&document, &JsValue::from_str("execCommand"))
        .ok()
        .and_then(|valeur| valeur.dyn_into::<js_sys::Function>().ok());
    if let Some(executer) = executer {
        let _ = executer.call1(&document, &JsValue::from_str("copy"));
    }
    let _ = corps.remove_child(&champ);
}
