//! # Le chat d'une app this-rs
//!
//! Quatre pièces, pour brancher un chat sur un harnais sans le réécrire :
//!
//! - [`evenement`] — la forme, bornée, de ce qu'un harnais dit à une page. La coquille qui
//!   fait tourner `this-harness` l'obtient par `evenement::du_harnais` (feature `harness`) ;
//! - [`Fil`] — le fil reconstruit depuis ces événements : messages, journal d'étapes, file
//!   d'attente, mesures. Pur, testable sans DOM ;
//! - [`Journal`] — côté coquille : les événements du run en cours, numérotés, pour qu'une
//!   fenêtre qui s'ouvre en cours de route rattrape le fil ([`Fil::recevoir_numerote`]) ;
//! - `Chat` (feature `ui`, par défaut) — le composant Leptos : en-tête, fil, file, état,
//!   composeur, sur toute la hauteur de son conteneur. Le fil est rendu par la brique
//!   `message` de `this-ui`, celle de l'Atelier : même bulle, même journal, même Markdown.
//!
//! ```ignore
//! // Coquille (Tauri) : chaque événement du harnais part vers la page.
//! if let Some(e) = this_chat::evenement::du_harnais(&event) { app.emit("chat", e)?; }
//!
//! // Page (Leptos) :
//! let fil = RwSignal::new(this_chat::Fil::new());
//! ecouter("chat", move |e| { fil.update(|f| { f.recevoir(&e); }); });
//! view! { <Chat fil=fil on_send=move |texte: String| invoke("dire", texte) on_stop=move |_| invoke("arreter", ()) /> }
//! ```
//!
//! Le composant ne parle à personne : il rend ce que le fil contient et remonte les gestes
//! (envoyer, arrêter, retirer de la file). L'hôte garde le transport, les droits et l'état.

#[cfg(feature = "ui")]
mod composeur;
pub mod evenement;
pub mod fil;
pub mod journal;
#[cfg(feature = "ui")]
mod vue;

pub use fil::{Arret, Effet, EnFile, Etape, EtatOutil, Fil, Libelle, Message, Role};
pub use journal::{Journal, Rejeu};
#[cfg(feature = "ui")]
pub use vue::{CSS, Chat, LibelleOutil, descripteur};

#[cfg(feature = "ui")]
pub use composeur::{CSS_COMPOSEUR, Composeur};
