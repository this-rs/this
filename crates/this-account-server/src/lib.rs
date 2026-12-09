//! `this-account-server` : le service de comptes de `this`, écrit avec `this`.
//!
//! - **Domaine** : `this-account` (pur) — toutes les règles.
//! - **Stockage** : [`store_obrain`] — un store obrain dédié, tout est relu au redémarrage.
//! - **Framework** : `ServerBuilder` + STS Ed25519 (feature `wami`) ; l'authentification des
//!   routes `/v1/me*` est celle du framework (jeton vérifié, audience `account`).
//! - **Émission des jetons** : le trait [`emetteur::Emetteur`] et son adaptateur.
//! - **Vérification** : [`canal::CanalVerification`], aujourd'hui [`canal::CanalSimule`].

pub mod alea;
pub mod api;
pub mod canal;
pub mod config;
pub mod emetteur;
pub mod limite;
pub mod store_obrain;

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use this::server::{RestExposure, ServerBuilder};
use this_account::{Comptes, ConfigComptes, Horloge, Instant};

use crate::canal::{CanalVerification, ConsoleCodes};
use crate::emetteur::{AUDIENCE_COMPTE, Emetteur, EmetteurStsMain};
use crate::limite::{Limiteur, Regles};
use crate::store_obrain::StoreObrain;

/// L'horloge du serveur : l'horloge système, ou une horloge injectée (tests).
#[derive(Clone)]
pub struct HorlogeServeur(Arc<dyn Horloge + Send + Sync>);

impl HorlogeServeur {
    pub fn systeme() -> Self {
        struct Systeme;
        impl Horloge for Systeme {
            fn maintenant(&self) -> Instant {
                Instant(chrono::Utc::now().timestamp_millis())
            }
        }
        Self(Arc::new(Systeme))
    }

    pub fn injectee(h: Arc<dyn Horloge + Send + Sync>) -> Self {
        Self(h)
    }
}

impl Horloge for HorlogeServeur {
    fn maintenant(&self) -> Instant {
        self.0.maintenant()
    }
}

/// Réglages de comportement des routes.
#[derive(Debug, Clone, Default)]
pub struct Reglages {
    pub faire_confiance_x_forwarded_for: bool,
    pub indicatif_defaut: Option<u16>,
}

/// Tout ce que les routes partagent.
pub struct Service {
    pub comptes: Comptes<StoreObrain, HorlogeServeur>,
    pub horloge: HorlogeServeur,
    pub canal: Arc<dyn CanalVerification>,
    pub emetteur: Arc<dyn Emetteur>,
    pub limiteur: Limiteur,
    pub regles: Regles,
    pub reglages: Reglages,
}

impl Service {
    pub fn maintenant(&self) -> Instant {
        self.horloge.maintenant()
    }
}

/// Ce qu'il faut pour assembler le serveur.
pub struct Parametres {
    pub store: StoreObrain,
    pub poivre: Vec<u8>,
    pub cle_privee_pem: String,
    pub cle_publique_pem: String,
    pub issuer: String,
    pub access_ttl_secs: u64,
    pub refresh_ttl_secs: u64,
    pub canal: Arc<dyn CanalVerification>,
    pub horloge: HorlogeServeur,
    pub regles: Regles,
    pub reglages: Reglages,
    pub age_minimal: Option<u8>,
}

/// Le serveur assemblé.
pub struct Assemblage {
    pub router: Router,
    pub service: Arc<Service>,
}

/// Monte le routeur : le framework (STS, `/auth/keys`, authentification) + les routes `/v1`.
pub fn assembler(p: Parametres) -> Result<Assemblage> {
    let auth: this::config::auth::AuthConfig = serde_json::from_value(serde_json::json!({
        "provider": "wami",
        // Les routes publiques (`/v1/auth/*`) passent sans jeton ; les routes `/v1/me*`
        // exigent un utilisateur authentifié et le vérifient elles-mêmes.
        "default_policy": "public",
        "wami": {
            "mode": "embedded",
            "private_key": p.cle_privee_pem,
            "public_key": p.cle_publique_pem,
            "issuer": p.issuer,
            "audience": AUDIENCE_COMPTE,
            "token_ttl_secs": p.access_ttl_secs,
            "refresh_ttl_secs": p.refresh_ttl_secs,
            "accept_legacy_tokens": false,
        }
    }))
    .context("configuration d'authentification")?;

    let host = ServerBuilder::new()
        .with_link_service(this::storage::InMemoryLinkService::new())
        // Pas d'entité CRUD : chaque route authentifie elle-même (voir `api::porteur`).
        .without_authorization()
        .with_auth_config(auth)
        .build_host()
        .context("construction de l'hôte")?;
    let sts = host
        .sts_state
        .as_ref()
        .context("le framework n'a pas monté le STS")?
        .sts
        .clone();
    let emetteur: Arc<dyn Emetteur> = Arc::new(EmetteurStsMain::brancher(sts)?);

    let mut config = ConfigComptes::new(p.poivre);
    if let Some(age) = p.age_minimal {
        config = config.avec_age_minimal(age);
    }
    let service = Arc::new(Service {
        comptes: Comptes::new(p.store, p.horloge.clone(), config),
        horloge: p.horloge,
        canal: p.canal,
        emetteur,
        limiteur: Limiteur::new(),
        regles: p.regles,
        reglages: p.reglages,
    });
    let router = RestExposure::build_router(Arc::new(host), vec![api::routes(service.clone())])
        .context("construction du routeur")?;
    Ok(Assemblage { router, service })
}

/// Le canal simulé et sa console, prêts à brancher.
pub fn canal_simule() -> (Arc<dyn CanalVerification>, ConsoleCodes) {
    let c = canal::CanalSimule::new();
    let console = c.console();
    (Arc::new(c), console)
}
