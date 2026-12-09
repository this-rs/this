//! `this-account-server` : le service de comptes de `this`, écrit avec `this`.
//!
//! - **Domaine** : `this-account` (pur) — toutes les règles.
//! - **Stockage** : [`store_obrain`] — un store obrain dédié, tout est relu au redémarrage.
//! - **Framework** (à venir) : `ServerBuilder` + STS Ed25519 (feature `wami`) ; l'authentification des
//!   routes `/v1/me*` est celle du framework (jeton vérifié, audience `account`).
//! - **Émission des jetons** : le trait [`emetteur::Emetteur`] et son adaptateur.
//! - **Vérification** : [`canal::CanalVerification`], aujourd'hui [`canal::CanalSimule`].

pub mod alea;
pub mod canal;
pub mod store_obrain;
