//! Composeur texte partagé. Transport, droits et actions métier restent à l'hôte.
use leptos::prelude::*;

pub const CSS_COMPOSEUR: &str = include_str!("composeur.css");

#[derive(Debug, PartialEq, Eq)]
enum Geste {
    Envoyer,
    Flux,
}

fn geste(touche: &str, compose: bool, maj: bool, modif: bool) -> Option<Geste> {
    if touche != "Enter" || compose {
        None
    } else if modif {
        Some(Geste::Flux)
    } else if maj {
        None
    } else {
        Some(Geste::Envoyer)
    }
}

#[component]
pub fn Composeur(
    brouillon: RwSignal<String>,
    champ: NodeRef<leptos::html::Textarea>,
    invite: Signal<String>,
    disponible: Signal<bool>,
    occupe: Signal<bool>,
    on_send: Callback<String>,
    #[prop(optional)] on_flux: Option<Callback<String>>,
    #[prop(optional)] on_stop: Option<Callback<()>>,
    #[prop(optional)] arret_demande: Option<Signal<bool>>,
    #[prop(optional, into)] outils: ViewFn,
) -> impl IntoView {
    let transmettre = move |flux: bool| {
        if !disponible.get_untracked() {
            return;
        }
        let texte = brouillon.get_untracked();
        if texte.trim().is_empty() {
            return;
        }
        brouillon.set(String::new());
        if flux && let Some(suite) = on_flux {
            suite.run(texte);
        } else {
            on_send.run(texte);
        }
        if let Some(zone) = champ.get_untracked() {
            let _ = zone.focus();
        }
    };
    let vide = move || !disponible.get() || brouillon.with(|b| b.trim().is_empty());
    let arret = move || arret_demande.is_some_and(|s| s.get());
    view! {
        <form class="tc-compose" aria-label="Écrire au harnais"
            on:submit=move |ev| { ev.prevent_default(); transmettre(false); }>
            <textarea class="tc-compose-field" aria-label="Message pour le harnais"
                rows="1" maxlength="4000" node_ref=champ placeholder=move || invite.get()
                disabled=move || !disponible.get() prop:value=move || brouillon.get()
                on:input=move |ev| brouillon.set(event_target_value(&ev))
                on:keydown=move |ev: web_sys::KeyboardEvent| {
                    if let Some(action) = geste(&ev.key(), ev.is_composing(), ev.shift_key(), ev.ctrl_key() || ev.meta_key()) {
                        ev.prevent_default();
                        transmettre(action == Geste::Flux);
                    }
                }></textarea>
            <div class="tc-compose-bar">
                <div class="tc-compose-tools">{outils.run()}</div>
                <div class="tc-compose-actions">
                    {on_flux.map(|_| view! {
                        <Show when=move || occupe.get()>
                            <button class="tc-compose-secondary tc-compose-flux" type="button"
                                disabled=vide title="Cmd ou Ctrl + Entrée"
                                on:click=move |_| transmettre(true)>"Dans le flux"</button>
                        </Show>
                    })}
                    {on_stop.map(|stop| view! {
                        <Show when=move || occupe.get()>
                            <button class="tc-compose-icon tc-compose-stop" type="button"
                                aria-label=move || if arret() { "Arrêt demandé" } else { "Arrêter" }
                                title="Arrêter (Échap)" disabled=arret on:click=move |_| stop.run(())>
                                <svg viewBox="0 0 20 20" fill="currentColor" aria-hidden="true"><rect x="5" y="5" width="10" height="10" rx="2" /></svg>
                            </button>
                        </Show>
                    })}
                    <button class="tc-compose-icon tc-compose-send" type="submit"
                        aria-label=move || if occupe.get() { "Mettre en file" } else { "Envoyer" }
                        title=move || if occupe.get() { "Mettre en file (Entrée)" } else { "Envoyer (Entrée)" } disabled=vide>
                        <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.8"
                            stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 15V5m-4 4 4-4 4 4" /></svg>
                    </button>
                </div>
            </div>
        </form>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raccourcis_texte_file_flux_et_ime() {
        assert_eq!(geste("Enter", false, false, false), Some(Geste::Envoyer));
        assert_eq!(geste("Enter", false, true, false), None);
        assert_eq!(geste("Enter", false, false, true), Some(Geste::Flux));
        assert_eq!(geste("Enter", false, true, true), Some(Geste::Flux));
        assert_eq!(geste("Enter", true, false, false), None);
        assert_eq!(geste("Escape", false, false, false), None);
    }
}
