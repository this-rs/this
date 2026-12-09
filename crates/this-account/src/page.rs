//! Ce que la PAGE voit du compte : l'état rendu par les commandes natives du client
//! (`this-account-client`) et les erreurs montrables. **Aucun jeton**, aucun ticket, aucun
//! code. Ces types sont ici, dans le domaine pur, pour que la page (wasm32) les relise sans
//! dépendre du client natif.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// L'état du compte tel que la page le reçoit. **Aucun jeton**, aucun ticket, aucun code.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EtatCompte {
    pub connecte: bool,
    pub pseudo: Option<String>,
    pub appareils: Vec<AppareilVue>,
    pub profil: Option<Value>,
    /// La révision du profil lu (version optimiste de l'écriture).
    pub profil_revision: Option<u64>,
    /// Où en est le parcours de connexion (hors connexion établie).
    pub parcours: EtapeParcours,
    /// Le dernier contact avec le serveur a échoué (réseau) : la session est gardée.
    pub hors_ligne: bool,
    /// Les identifiants vérifiés du compte (téléphone, email), lus par `GET /v1/me`.
    #[serde(default)]
    pub identifiants: Vec<IdentifiantVue>,
    /// Les identités rattachées au compte (forge, atrium, voix…), lues par `GET /v1/me`.
    #[serde(default)]
    pub identites: Vec<IdentiteVue>,
    /// Une modification du profil faite hors ligne, ou en conflit : pas encore acquittée par
    /// le serveur. `profil` reste la version du serveur ; la page affiche celle-ci par-dessus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profil_attente: Option<Value>,
    /// La modification en attente est en conflit avec une version plus récente du serveur :
    /// rien n'a été écrasé, la personne doit garder la sienne ou prendre celle du serveur.
    #[serde(default)]
    pub profil_conflit: bool,
}

/// Un identifiant vérifié du compte, vu par la page. Le sien : la page l'affiche.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IdentifiantVue {
    /// `telephone` ou `email`.
    pub kind: String,
    pub valeur: String,
    pub verifie_le: i64,
}

/// Une identité rattachée au compte, vue par la page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IdentiteVue {
    /// `forge`, `atrium`, `voix` ou `po`.
    pub kind: String,
    pub sujet: String,
    pub rattache_le: i64,
}

/// L'étape du parcours de connexion vue par la page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "etape", rename_all = "snake_case")]
pub enum EtapeParcours {
    #[default]
    Aucune,
    /// Code envoyé ; délais imposés par le serveur, en secondes.
    CodeEnvoye {
        expire_dans_s: u64,
        renvoi_apres_s: u64,
    },
    /// Identifiant vérifié, compte inconnu : choisir un pseudo.
    InscriptionRequise,
}

/// Un appareil du compte, vu par la page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppareilVue {
    pub id: String,
    pub nom: String,
    pub plateforme: String,
    /// Clé publique Ed25519 (hex) — publique, pas un secret.
    pub cle_publique: String,
    pub ajoute_le: i64,
    pub derniere_vue: i64,
    pub revoque_le: Option<i64>,
    /// C'est l'appareil de cette session.
    pub courant: bool,
}

/// Erreur rendue à la page : un code stable et un message. Aucun jeton.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[error("{code} : {message}")]
pub struct ErreurPage {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reessayer_apres_s: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub essais_restants: Option<u64>,
}
