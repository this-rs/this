//! L'émission des jetons, derrière un trait local.
//!
//! Le serveur ne parle au STS que par [`Emetteur`] : changer de STS (celui de `main`, puis
//! celui de C1b) ne change qu'un adaptateur. Les routes ne savent rien du mécanisme.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use this::core::auth::sts::{
    AnnuaireVerification, IdentiteVerifiee, LoginCredentials, StsService, TokenPair,
};
use this_account::{AppareilId, CompteId};
use uuid::Uuid;

/// L'audience des jetons du service de comptes lui-même (`/v1/me`).
pub const AUDIENCE_COMPTE: &str = "account";

/// Ce pour quoi on émet.
#[derive(Debug, Clone)]
pub struct DemandeJetons {
    pub compte: CompteId,
    /// L'appareil de la session (porté dans le jeton quand l'émetteur le sait).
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
    /// Révoque les sessions (familles de refresh) d'un appareil. Rend le nombre révoqué.
    fn revoquer_appareil(
        &self,
        compte: CompteId,
        appareil: &AppareilId,
    ) -> Result<u64, ErreurEmission>;
}

// ── Adaptateur provisoire : le STS de `main` ──────────────────────────────────────────
//
// Le STS de `main` n'émet que par `login(username, password)` (`issue_token_pair` est
// `pub(crate)`). L'adaptateur passe donc par la seule couture publique, l'annuaire
// délégué : il dépose un **nonce à usage unique** (256 bits d'aléa système) pour le
// compte, appelle `login(compte, nonce)`, et l'annuaire consomme le nonce. Le nonce ne
// quitte jamais le processus ; `/auth/token` (monté par le framework) passe par le même
// annuaire et n'accepte donc rien d'autre. Limites connues, levées par C1b : une seule
// audience (celle du STS), pas de `device_id` dans le jeton, révocation par appareil
// impossible.

/// L'annuaire interne : nonce → identité, consommé à la première lecture.
#[derive(Default)]
struct NoncesInternes(Mutex<HashMap<String, IdentiteVerifiee>>);

impl AnnuaireVerification for NoncesInternes {
    fn verifier_identite(&self, username: &str, mot_de_passe: &str) -> Option<IdentiteVerifiee> {
        let mut m = self.0.lock().ok()?;
        let identite = m.remove(mot_de_passe)?;
        (identite.user_id.to_string() == username).then_some(identite)
    }
}

/// L'émetteur sur le STS actuel de `main`.
pub struct EmetteurStsMain {
    sts: Arc<StsService>,
    nonces: Arc<NoncesInternes>,
}

impl EmetteurStsMain {
    /// Branche l'émetteur sur le STS du framework (celui que sert `/auth/*`). Échoue si un
    /// autre annuaire y est déjà branché.
    pub fn brancher(sts: Arc<StsService>) -> anyhow::Result<Self> {
        let nonces = Arc::new(NoncesInternes::default());
        if !sts.set_directory(nonces.clone()) {
            anyhow::bail!("le STS a déjà un annuaire : l'émetteur ne peut pas s'y brancher");
        }
        Ok(Self { sts, nonces })
    }
}

impl Emetteur for EmetteurStsMain {
    fn audiences(&self) -> Vec<String> {
        vec![self.sts.audience().to_string()]
    }

    fn emettre(&self, demande: &DemandeJetons) -> Result<Jetons, ErreurEmission> {
        if demande.audience != self.sts.audience() {
            return Err(ErreurEmission::AudienceRefusee(demande.audience.clone()));
        }
        let nonce = hex::encode(crate::alea::octets(32));
        let user_id: Uuid = demande.compte.0;
        self.nonces
            .0
            .lock()
            .map_err(|_| ErreurEmission::Interne("verrou empoisonné".into()))?
            .insert(
                nonce.clone(),
                IdentiteVerifiee {
                    user_id,
                    // Un compte = son propre locataire (le rattachement multi-locataire
                    // viendra avec les droits, C2b).
                    tenant_id: user_id,
                    roles: Vec::new(),
                },
            );
        let paire = self.sts.login(&LoginCredentials {
            username: user_id.to_string(),
            password: nonce.clone(),
        });
        // Un nonce non consommé (échec de login) ne doit pas survivre.
        if let Ok(mut m) = self.nonces.0.lock() {
            m.remove(&nonce);
        }
        paire
            .map(|p| Jetons::depuis(p, &demande.audience))
            .map_err(|e| ErreurEmission::Interne(e.to_string()))
    }

    fn revoquer_appareil(
        &self,
        _compte: CompteId,
        _appareil: &AppareilId,
    ) -> Result<u64, ErreurEmission> {
        Err(ErreurEmission::NonDisponible(
            "révocation des refresh par appareil (attend le STS de C1b)",
        ))
    }
}
