//! `this-account-server` : le service de comptes de `this`, écrit avec `this`.
//!
//! - **Domaine** : `this-account` (pur) — toutes les règles.
//! - **Stockage** : [`store_obrain`] — un store obrain dédié, tout est relu au redémarrage.
//! - **Framework** : `ServerBuilder` + STS Ed25519 (feature `wami`) ; l'authentification des
//!   routes `/v1/me*` est celle du framework (jeton vérifié, audience `account`).
//! - **Émission des jetons** : le trait [`emetteur::Emetteur`] et son adaptateur.
//! - **Vérification** : [`canal::CanalVerification`], aujourd'hui [`canal::CanalSimule`].
//! - **Droits** : [`droits`] — personne → service → rôle, dans l'IAM matérialisé de `this`,
//!   projetés dans les claims `roles`/`scopes` (décision fdb285ce).
//! - **Administration** : [`admin`] (`/v1/admin/*`) et [`cli`] (amorçage du premier admin).

pub mod admin;
pub mod alea;
mod amorce;
pub mod api;
pub mod canal;
pub mod cli;
pub mod conditions;
pub mod config;
pub mod droits;
pub mod emetteur;
pub mod limite;
pub mod store_obrain;

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use this::server::{RestExposure, ServerBuilder};
use this_account::{Annuaire, Comptes, ConfigComptes, Horloge, Instant};

use crate::canal::{CanalVerification, ConsoleCodes};
use crate::droits::Droits;
use crate::emetteur::{
    AUDIENCE_COMPTE, AUDIENCES_SERVICES, AnnuaireComptes, Emetteur, EmetteurSts,
};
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
    /// Les identifiants qui reçoivent `account.admin` (`bootstrap_admins`).
    pub admins_initiaux: Vec<String>,
    pub faire_confiance_x_forwarded_for: bool,
    pub indicatif_defaut: Option<u16>,
    /// Les audiences de service qui exigent un abonnement actif (aucune par défaut).
    pub services_payants: Vec<String>,
}

/// Tout ce que les routes partagent.
pub struct Service {
    pub(crate) admins_initiaux: Vec<this_account::IdentifiantNormalise>,
    pub comptes: Comptes<StoreObrain, HorlogeServeur>,
    pub droits: Droits,
    pub horloge: HorlogeServeur,
    pub canal: Arc<dyn CanalVerification>,
    pub emetteur: Arc<dyn Emetteur>,
    pub limiteur: Limiteur,
    pub regles: Regles,
    pub reglages: Reglages,
    /// L'annuaire des services de l'opérateur.
    pub annuaire: Annuaire,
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
    pub annuaire: Annuaire,
}

/// Le serveur assemblé.
pub struct Assemblage {
    pub router: Router,
    pub service: Arc<Service>,
}

/// Monte le routeur : le framework (STS, `/auth/keys`, authentification) + les routes `/v1`.
pub fn assembler(p: Parametres) -> Result<Assemblage> {
    use this::core::auth::sts::StsService;
    use this::server::exposure::rest::auth_routes::{StsState, auth_router};
    use this::storage::ObrainRefreshStore;

    // Le framework vérifie les jetons (signature, émetteur, audience `account`, jeton
    // d'accès) et pose l'AuthContext. Mode `sts` : il n'émet rien lui-même ; l'émetteur
    // est le STS construit ci-dessous, avec ses audiences et son store de refresh.
    let auth: this::config::auth::AuthConfig = serde_json::from_value(serde_json::json!({
        "provider": "wami",
        // Les routes publiques (`/v1/auth/*`) passent sans jeton ; les routes `/v1/me*`
        // exigent un utilisateur authentifié et le vérifient elles-mêmes.
        "default_policy": "public",
        "wami": {
            "mode": "sts",
            "public_key": p.cle_publique_pem,
            "issuer": p.issuer,
            "audience": AUDIENCE_COMPTE,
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

    // Le STS du framework (C1b) : une instance, une clé, audiences `account` + services,
    // refresh opaques persistés dans le MÊME store obrain que les comptes.
    let refresh = Arc::new(
        ObrainRefreshStore::depuis_store(p.store.obrain()).context("store de refresh du STS")?,
    );
    let mut sts = StsService::new(&p.cle_privee_pem, p.issuer.clone())?
        .with_audience(AUDIENCE_COMPTE)
        .with_audiences(AUDIENCES_SERVICES)
        .with_legacy_tokens(false)
        .with_refresh_store(refresh);
    sts.set_access_ttl_secs(p.access_ttl_secs);
    sts.set_refresh_ttl_secs(p.refresh_ttl_secs);
    let sts = Arc::new(sts);
    let droits = Droits::new(p.store.obrain());
    if !sts.set_directory(Arc::new(AnnuaireComptes {
        store: p.store.clone(),
        droits: droits.clone(),
    })) {
        anyhow::bail!("le STS a déjà un annuaire");
    }
    let etat_sts = Arc::new(StsState {
        sts: sts.clone(),
        public_key_pem: p.cle_publique_pem.clone(),
        decoding_key: jsonwebtoken::DecodingKey::from_ed_pem(p.cle_publique_pem.as_bytes())
            .context("clé publique illisible")?,
    });
    let emetteur: Arc<dyn Emetteur> = Arc::new(EmetteurSts::new(sts, droits.clone()));

    let mut config = ConfigComptes::new(p.poivre);
    if let Some(age) = p.age_minimal {
        config = config.avec_age_minimal(age);
    }
    let admins_initiaux = amorce::lire(&p.reglages.admins_initiaux, p.reglages.indicatif_defaut)?;
    let service = Arc::new(Service {
        admins_initiaux,
        comptes: Comptes::new(p.store, p.horloge.clone(), config),
        droits,
        horloge: p.horloge,
        canal: p.canal,
        emetteur,
        limiteur: Limiteur::new(),
        regles: p.regles,
        reglages: p.reglages,
        annuaire: p.annuaire,
    });
    // Les comptes déjà inscrits n'attendent pas leur prochaine connexion.
    for compte in service.comptes.store().comptes()? {
        amorce::nommer_si_prevu(&service, &compte)?;
    }
    let router = RestExposure::build_router(
        Arc::new(host),
        vec![
            api::routes(service.clone()),
            admin::routes(service.clone()),
            conditions::routes(service.clone()),
            auth_router(etat_sts),
        ],
    )
    .context("construction du routeur")?;
    Ok(Assemblage { router, service })
}

/// Le canal simulé et sa console, prêts à brancher.
pub fn canal_simule() -> (Arc<dyn CanalVerification>, ConsoleCodes) {
    let c = canal::CanalSimule::new();
    let console = c.console();
    (Arc::new(c), console)
}
