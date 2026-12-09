//! # `this-account-client` : le client natif du service de comptes
//!
//! Ce qu'une app `this` (Tauri, macOS et iOS) branche pour se connecter à
//! `this-account-server`, sans rien réimplémenter :
//!
//! - **Session au trousseau** : [`StockageSession`] ; [`TrousseauApple`] sur macOS/iOS
//!   (même mécanisme que `forge-session` de l'Atelier), [`SessionMemoire`] ailleurs.
//! - **Rafraîchissement transparent** : avant expiration ET sur 401, avec une seule requête
//!   de refresh en vol à la fois (un refresh rejoué révoquerait la famille côté serveur).
//! - **Validateur au premier plan** : [`ClientCompte::valider_au_premier_plan`] garde la
//!   session si le serveur est injoignable, rend un état déconnecté propre si le refresh est
//!   révoqué.
//! - **Déconnexion** : révoque la famille de refresh de l'appareil côté serveur.
//! - **Appareil** : enregistré avec la clé Ed25519 FOURNIE par l'appelant
//!   ([`ConfigClient::cle_appareil`]) ; le crate n'en génère jamais.
//! - **Page** : ne reçoit que [`EtatCompte`] / [`ErreurPage`], jamais un jeton. Le jeton de
//!   service ([`ClientCompte::jeton_service`]) reste à la coquille.
//! - **Administration** : les méthodes `admin_*` de [`ClientCompte`] appellent `/v1/admin/*`
//!   (rôle `account.admin`). Aucune commande Tauri générique : seule la console les expose.
//! - **Tauri** (feature `tauri`) : commandes génériques dans [`tauri`](crate::tauri).

mod admin;
pub mod attente;
pub mod client;
pub mod session;
#[cfg(feature = "tauri")]
pub mod tauri;

pub use attente::{AttenteMemoire, StockageAttente};
pub use client::{
    AppareilVue, ClientCompte, ConfigClient, ErreurCompte, ErreurPage, EtapeParcours, EtatCompte,
    Horloge, HorlogeSysteme, IdentifiantVue, IdentiteVue, JetonService, valider_url_service,
};
#[cfg(target_vendor = "apple")]
pub use session::TrousseauApple;
pub use session::{
    COMPTE_TROUSSEAU, ErreurStockage, SessionMemoire, StockageSession, stockage_par_defaut,
};
pub use this_account::{EntreeAnnuaire, Plateforme};
