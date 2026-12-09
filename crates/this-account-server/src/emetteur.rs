//! L'émission des jetons, derrière un trait local.
//!
//! Le serveur ne parle au STS que par [`Emetteur`] : les routes ne savent rien du mécanisme.
//! L'adaptateur [`EmetteurSts`] branche le STS du framework étendu par C1b :
//! `issue_for` (identité déjà vérifiée, audience choisie dans une liste autorisée,
//! `device_id`), refresh opaques persistés par appareil, révocation par appareil.

use std::sync::Arc;

use serde::Serialize;
use this::core::auth::sts::{
    AnnuaireVerification, IdentiteVerifiee, IssueOptions, StsService, TokenPair,
};
use this_account::store::StoreComptes;
use this_account::{AppareilId, CompteId};
use uuid::Uuid;

use crate::store_obrain::StoreObrain;

/// L'audience des jetons du service de comptes lui-même (`/v1/me`).
pub const AUDIENCE_COMPTE: &str = "account";
/// Les audiences des services pour lesquels le compte obtient un jeton de service.
pub const AUDIENCES_SERVICES: [&str; 2] = ["voix", "atrium"];

/// Ce pour quoi on émet.
#[derive(Debug, Clone)]
pub struct DemandeJetons {
    pub compte: CompteId,
    /// L'appareil de la session, porté dans le jeton (`device_id`).
    pub appareil: Option<AppareilId>,
    pub audience: String,
}

/// Les jetons rendus au client.
#[derive(Debug, Clone, Serialize)]
pub struct Jetons {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: i64,
    pub token_type: String,
    pub audience: String,
}

impl Jetons {
    fn depuis(p: TokenPair, audience: &str) -> Self {
        Self {
            access_token: p.access_token,
            refresh_token: p.refresh_token,
            expires_in: p.expires_in,
            token_type: p.token_type,
            audience: audience.to_string(),
        }
    }
}

/// Erreurs d'émission.
#[derive(Debug, thiserror::Error)]
pub enum ErreurEmission {
    #[error("audience non prise en charge : {0}")]
    AudienceRefusee(String),
    #[error("fonction non disponible avec cet émetteur : {0}")]
    NonDisponible(&'static str),
    #[error("émission impossible : {0}")]
    Interne(String),
}

/// L'émetteur de jetons du service de comptes.
pub trait Emetteur: Send + Sync {
    /// Les audiences pour lesquelles il sait émettre.
    fn audiences(&self) -> Vec<String>;
    /// Émet une paire de jetons pour une identité DÉJÀ vérifiée par le serveur.
    fn emettre(&self, demande: &DemandeJetons) -> Result<Jetons, ErreurEmission>;
    /// Révoque toutes les sessions (familles de refresh) d'un appareil, pour toutes les
    /// audiences. Rend le nombre de familles révoquées.
    fn revoquer_appareil(
        &self,
        compte: CompteId,
        appareil: &AppareilId,
    ) -> Result<u64, ErreurEmission>;
    /// L'appareil porté par un jeton dont la signature est valide (`None` sinon).
    fn appareil_du_jeton(&self, jeton: &str) -> Option<String>;
}

/// La clé de session d'un appareil pour une audience : l'audience du compte garde l'id de
/// l'appareil ; un service a sa propre famille (`device-…:voix`), pour qu'émettre un jeton
/// de service ne révoque pas la session du compte sur cet appareil.
fn session_appareil(appareil: &AppareilId, audience: &str) -> String {
    if audience == AUDIENCE_COMPTE {
        appareil.to_string()
    } else {
        format!("{appareil}:{audience}")
    }
}

/// L'annuaire que le STS consulte à chaque refresh : le compte doit exister et être actif.
/// Aucun mot de passe : `verifier_identite` refuse tout (`/auth/token` ne connecte
/// personne ; la connexion passe par `/v1/auth/verify`).
pub struct AnnuaireComptes(pub StoreObrain);

fn identite(compte: CompteId) -> IdentiteVerifiee {
    IdentiteVerifiee {
        user_id: compte.0,
        // Un compte = son propre locataire (le rattachement à des locataires partagés
        // viendra avec les droits, C2b).
        tenant_id: compte.0,
        roles: Vec::new(),
        scopes: Vec::new(),
    }
}

impl AnnuaireVerification for AnnuaireComptes {
    fn verifier_identite(&self, _username: &str, _mot_de_passe: &str) -> Option<IdentiteVerifiee> {
        None
    }

    fn relire_identite(&self, user_id: Uuid) -> Option<IdentiteVerifiee> {
        let compte = self.0.compte(CompteId(user_id)).ok().flatten()?;
        compte.est_actif().then(|| identite(compte.id))
    }
}

/// L'émetteur sur le STS du framework (C1b).
pub struct EmetteurSts {
    sts: Arc<StsService>,
}

impl EmetteurSts {
    pub fn new(sts: Arc<StsService>) -> Self {
        Self { sts }
    }
}

impl Emetteur for EmetteurSts {
    fn audiences(&self) -> Vec<String> {
        self.sts.audiences().to_vec()
    }

    fn emettre(&self, demande: &DemandeJetons) -> Result<Jetons, ErreurEmission> {
        if !self.sts.is_allowed_audience(&demande.audience) {
            return Err(ErreurEmission::AudienceRefusee(demande.audience.clone()));
        }
        let mut ext = serde_json::Map::new();
        if let Some(a) = &demande.appareil {
            ext.insert("device".into(), serde_json::json!(a.as_str()));
        }
        self.sts
            .issue_for(
                &identite(demande.compte),
                IssueOptions {
                    audience: Some(demande.audience.clone()),
                    device_id: demande
                        .appareil
                        .as_ref()
                        .map(|a| session_appareil(a, &demande.audience)),
                    ext,
                },
            )
            .map(|p| Jetons::depuis(p, &demande.audience))
            .map_err(|e| ErreurEmission::Interne(e.to_string()))
    }

    fn revoquer_appareil(
        &self,
        compte: CompteId,
        appareil: &AppareilId,
    ) -> Result<u64, ErreurEmission> {
        let mut total = 0;
        for aud in self.sts.audiences() {
            total += self
                .sts
                .revoke_device(compte.0, &session_appareil(appareil, aud))
                .map_err(|e| ErreurEmission::Interne(e.to_string()))?;
        }
        Ok(total)
    }

    fn appareil_du_jeton(&self, jeton: &str) -> Option<String> {
        let claims = self.sts.verify_signature(jeton).ok()?;
        claims
            .ext
            .get("device")
            .and_then(|v| v.as_str())
            .map(String::from)
    }
}
