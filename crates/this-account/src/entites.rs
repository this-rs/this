//! Les entités du domaine : compte, identifiant vérifié, appareil, identité rattachée.

use crate::normalisation::{IdentifiantNormalise, TypeIdentifiant};
use crate::{Alea, Erreur, Instant, Resultat};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

/// Identifiant de compte : un UUID v4 tiré de l'[`Alea`] injecté.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CompteId(pub Uuid);

impl CompteId {
    pub fn generer(alea: &mut dyn Alea) -> Self {
        let mut octets = [0u8; 16];
        alea.remplir(&mut octets);
        Self(uuid::Builder::from_random_bytes(octets).into_uuid())
    }
}

impl fmt::Display for CompteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// L'état d'un compte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatutCompte {
    #[default]
    Active,
    Suspended,
    Closed,
}

impl StatutCompte {
    pub fn code(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Suspended => "suspended",
            Self::Closed => "closed",
        }
    }
}

/// Un compte : une personne. Le pseudo est normalisé et unique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compte {
    pub id: CompteId,
    pub pseudo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub naissance: Option<NaiveDate>,
    pub statut: StatutCompte,
    pub cree_le: Instant,
}

impl Compte {
    pub fn est_actif(&self) -> bool {
        self.statut == StatutCompte::Active
    }
}

/// Un identifiant de connexion vérifié (téléphone ou email), unique au niveau global.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identifiant {
    pub valeur: IdentifiantNormalise,
    pub compte: CompteId,
    pub verifie_le: Instant,
}

impl Identifiant {
    pub fn kind(&self) -> TypeIdentifiant {
        self.valeur.kind()
    }
}

/// La clé publique Ed25519 d'un appareil — celle que l'appareil garde au trousseau
/// (`trust.rs` de l'Atelier), la même pour le maillage, Atrium et le compte.
///
/// Sérialisée en hexadécimal minuscule (64 caractères). Ne se construit que depuis un point
/// valide de la courbe.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CleAppareil([u8; 32]);

impl CleAppareil {
    pub fn depuis_octets(octets: [u8; 32]) -> Resultat<Self> {
        ed25519_dalek::VerifyingKey::from_bytes(&octets)
            .map_err(|_| Erreur::CleAppareilInvalide)?;
        Ok(Self(octets))
    }

    pub fn depuis_hex(s: &str) -> Resultat<Self> {
        let mut octets = [0u8; 32];
        hex::decode_to_slice(s.trim(), &mut octets).map_err(|_| Erreur::CleAppareilInvalide)?;
        Self::depuis_octets(octets)
    }

    pub fn octets(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn hex(&self) -> String {
        hex::encode(self.0)
    }

    /// L'identifiant de l'appareil : `device-` + les 8 premiers octets de la clé en
    /// hexadécimal — exactement `trust::key_id` de l'Atelier.
    pub fn appareil_id(&self) -> AppareilId {
        AppareilId(format!("device-{}", hex::encode(&self.0[..8])))
    }
}

impl fmt::Debug for CleAppareil {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CleAppareil({})", self.hex())
    }
}

impl TryFrom<String> for CleAppareil {
    type Error = Erreur;
    fn try_from(s: String) -> Resultat<Self> {
        Self::depuis_hex(&s)
    }
}

impl From<CleAppareil> for String {
    fn from(c: CleAppareil) -> String {
        c.hex()
    }
}

/// Identifiant d'appareil, dérivé de sa clé (voir [`CleAppareil::appareil_id`]).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AppareilId(String);

impl AppareilId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AppareilId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// La plateforme d'un appareil.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Plateforme {
    Macos,
    Ios,
}

/// Un appareil rattaché à un compte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appareil {
    pub id: AppareilId,
    pub compte: CompteId,
    pub cle: CleAppareil,
    pub nom: String,
    pub plateforme: Plateforme,
    pub ajoute_le: Instant,
    pub derniere_vue: Instant,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoque_le: Option<Instant>,
}

impl Appareil {
    pub fn est_revoque(&self) -> bool {
        self.revoque_le.is_some()
    }
}

/// Le service externe d'une identité rattachée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeIdentite {
    Forge,
    Atrium,
    Voix,
    Po,
}

impl TypeIdentite {
    pub fn code(self) -> &'static str {
        match self {
            Self::Forge => "forge",
            Self::Atrium => "atrium",
            Self::Voix => "voix",
            Self::Po => "po",
        }
    }
}

/// Une identité d'un service externe rattachée à un compte. Le couple `(kind, sujet)` n'est
/// rattaché qu'à UN compte.
///
/// `preuve` décrit comment la possession a été prouvée (ex. `"forge:login"`,
/// `"atrium:signature"`) : c'est une trace d'audit, jamais un secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentiteRattachee {
    pub kind: TypeIdentite,
    pub sujet: String,
    pub compte: CompteId,
    pub rattache_le: Instant,
    pub preuve: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{AleaDeterministe, cle_appareil};

    #[test]
    fn cle_appareil_valide_et_id_comme_trust_rs() {
        let cle = cle_appareil(7);
        let relue = CleAppareil::depuis_hex(&cle.hex()).unwrap();
        assert_eq!(relue, cle);
        let id = cle.appareil_id();
        assert!(id.as_str().starts_with("device-"));
        assert_eq!(id.as_str().len(), "device-".len() + 16);
        let json = serde_json::to_string(&cle).unwrap();
        assert_eq!(serde_json::from_str::<CleAppareil>(&json).unwrap(), cle);
    }

    #[test]
    fn cle_appareil_refusee() {
        assert_eq!(
            CleAppareil::depuis_hex("zz"),
            Err(Erreur::CleAppareilInvalide)
        );
        assert_eq!(
            CleAppareil::depuis_hex(&"ab".repeat(31)),
            Err(Erreur::CleAppareilInvalide)
        );
    }

    #[test]
    fn compte_id_depuis_l_alea() {
        let mut a = AleaDeterministe::new(1);
        let x = CompteId::generer(&mut a);
        let y = CompteId::generer(&mut a);
        assert_ne!(x, y);
        assert_eq!(x.0.get_version_num(), 4);
    }
}
