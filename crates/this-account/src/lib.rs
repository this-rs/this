//! Domaine **pur** du service de comptes de `this`.
//!
//! Ce crate tient les règles ; il ne parle à rien. Aucune I/O réseau, aucun disque, aucune
//! horloge système, aucun générateur d'aléa implicite : le temps arrive par [`Horloge`],
//! l'aléa par [`Alea`], la persistance par les traits de [`store`]. Il compile en natif et
//! pour `wasm32-unknown-unknown` : les types du [`parcours`] servent aussi à la vue.
//!
//! Contenu :
//! - [`annuaire`] : les adresses des services remises à l'app, filtrées par droit ;
//! - [`entites`] : compte, identifiant vérifié (téléphone | email), appareil (clé Ed25519),
//!   identité rattachée (forge | atrium | voix | po) ;
//! - [`normalisation`] : E.164 avec l'indicatif **choisi** (jamais `+33` en dur), email en
//!   minuscules ;
//! - [`regles`] : pseudo (`^[a-z0-9_]{3,30}$` après normalisation), âge minimal ;
//! - [`challenge`] : code de vérification (6 chiffres, haché, TTL ≤ 10 min, ≤ 5 essais) et
//!   ticket d'inscription à usage unique ;
//! - [`parcours`] : machine d'états du parcours d'inscription/connexion ;
//! - [`conditions`] : CGU/CGV versionnées, acceptation, état d'abonnement (sans paiement) ;
//! - [`droits`] : le catalogue personne → service → rôle (`admin`, `membre`, droits par
//!   service) et sa projection vers les claims `roles`/`scopes` ;
//! - [`profil`] : profil versionné, sections `voix` et `forge`, sans aucun jeton ;
//! - [`service`] : l'orchestration des règles au-dessus des stores ;
//! - [`store`] / [`memoire`] : les contrats de persistance et leur implémentation mémoire ;
//! - [`descripteur`] : le `ModuleDescriptor` du module `account` ;
//! - [`page`] : ce que la page reçoit des commandes natives (jamais un jeton) ;
//! - [`vues`] : les vues déclarées du parcours (8 étapes) et de l'écran « Compte », rendues
//!   par `this-ui` dans toute app `this`.
//!
//! Règle générale : **deny by default**. Toute entrée invalide rend une [`Erreur`], jamais
//! une panique.

use serde::{Deserialize, Serialize};

pub mod annuaire;
pub mod challenge;
pub mod conditions;
pub mod descripteur;
pub mod droits;
pub mod entites;
pub mod memoire;
pub mod normalisation;
pub mod page;
pub mod parcours;
pub mod profil;
pub mod regles;
pub mod service;
pub mod store;
pub mod vues;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use annuaire::{Annuaire, EntreeAnnuaire};
pub use challenge::{
    Challenge, ChallengeId, CodeClair, EtatChallenge, PolitiqueChallenge, SecretTicket,
    TicketInscription,
};
pub use droits::Droit;
pub use entites::{
    Appareil, AppareilId, CleAppareil, Compte, CompteId, Identifiant, IdentiteRattachee,
    Plateforme, StatutCompte, TypeIdentite,
};
pub use normalisation::{IdentifiantNormalise, Indicatif, TypeIdentifiant};
pub use parcours::{Etape, Evenement, Parcours};
pub use profil::Profil;
pub use service::{Comptes, ConfigComptes, Inscription, IssueVerification};
pub use store::Stores;

/// Un instant, en millisecondes depuis l'époque Unix (UTC).
///
/// Le crate ne lit jamais l'horloge : chaque instant vient d'une [`Horloge`] injectée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Instant(pub i64);

impl Instant {
    /// L'instant décalé de `ms` millisecondes (saturé, jamais de débordement).
    pub fn plus_ms(self, ms: u64) -> Self {
        Self(self.0.saturating_add(i64::try_from(ms).unwrap_or(i64::MAX)))
    }

    /// La date civile UTC de cet instant.
    pub fn date_utc(self) -> Option<chrono::NaiveDate> {
        chrono::DateTime::from_timestamp_millis(self.0).map(|d| d.date_naive())
    }
}

/// La source du temps. Le serveur fournit l'horloge système ; les tests, une horloge fixe.
pub trait Horloge {
    fn maintenant(&self) -> Instant;
}

impl<H: Horloge + ?Sized> Horloge for &H {
    fn maintenant(&self) -> Instant {
        (**self).maintenant()
    }
}

/// La source d'aléa. Le serveur fournit un générateur cryptographique (OS) ; aucun
/// générateur n'est choisi ici, et aucun n'est déterministe hors `test_support`.
pub trait Alea {
    fn remplir(&mut self, octets: &mut [u8]);
}

/// Toutes les erreurs du domaine. Chaque variante a un code stable (`account.…`), déclaré
/// dans le descripteur du module.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Erreur {
    #[error("indicatif pays invalide")]
    IndicatifInvalide,
    #[error("numéro de téléphone invalide")]
    TelephoneInvalide,
    #[error("adresse email invalide")]
    EmailInvalide,
    #[error("pseudo invalide (3 à 30 caractères a-z, 0-9, _)")]
    PseudoInvalide,
    #[error("pseudo déjà pris")]
    PseudoPris,
    #[error("identifiant déjà rattaché à un compte")]
    IdentifiantPris,
    #[error("identité déjà rattachée à un autre compte")]
    IdentiteDejaRattachee,
    #[error("identité externe invalide (sujet vide)")]
    IdentiteInvalide,
    #[error("date de naissance invalide")]
    NaissanceInvalide,
    #[error("date de naissance requise")]
    NaissanceRequise,
    #[error("âge minimal non atteint ({minimum} ans)")]
    AgeInsuffisant { minimum: u8 },
    #[error("politique de vérification invalide (TTL ≤ 10 min, 1 à 5 essais)")]
    PolitiqueInvalide,
    #[error("code incorrect ({restants} essai(s) restant(s))")]
    CodeIncorrect { restants: u8 },
    #[error("code expiré")]
    CodeExpire,
    #[error("nombre d'essais épuisé")]
    EssaisEpuises,
    #[error("vérification déjà close")]
    ChallengeClos,
    #[error("vérification inconnue")]
    ChallengeInconnu,
    #[error("ticket d'inscription inconnu")]
    TicketInconnu,
    #[error("ticket d'inscription déjà utilisé")]
    TicketDejaUtilise,
    #[error("ticket d'inscription expiré")]
    TicketExpire,
    #[error("clé d'appareil invalide")]
    CleAppareilInvalide,
    #[error("appareil déjà lié à un compte")]
    AppareilDejaLie,
    #[error("appareil inconnu")]
    AppareilInconnu,
    #[error("compte inconnu")]
    CompteInconnu,
    #[error("compte inactif")]
    CompteInactif,
    #[error("étape du parcours invalide")]
    TransitionInvalide,
    #[error("version de profil inconnue : {0}")]
    ProfilVersionInconnue(u32),
    #[error("profil illisible : {0}")]
    ProfilIllisible(String),
    #[error("le profil ne porte aucun secret (champ refusé : {0})")]
    ProfilContientSecret(String),
    #[error("conflit de version du profil (attendu {attendue:?}, actuelle {actuelle:?})")]
    ConflitVersion {
        attendue: Option<u64>,
        actuelle: Option<u64>,
    },
    #[error("droit inconnu (hors catalogue service.rôle)")]
    DroitInconnu,
    #[error("identité rattachée inconnue")]
    IdentiteInconnue,
    #[error("invitation invalide, expirée ou déjà utilisée")]
    InvitationInvalide,
    #[error("le dernier administrateur ne peut pas perdre son rôle ni son compte")]
    DernierAdmin,
    #[error("conditions non acceptées")]
    ConditionsNonAcceptees,
    #[error("abonnement requis")]
    AbonnementRequis,
    #[error("version de conditions déjà publiée (immuable)")]
    ConditionsDejaPubliees,
    #[error("version de conditions inconnue ou pas encore en vigueur")]
    ConditionsInconnues,
    #[error("stockage indisponible : {0}")]
    Stockage(String),
}

impl Erreur {
    /// Le code stable de l'erreur, dans l'espace de noms du module.
    pub fn code(&self) -> &'static str {
        match self {
            Erreur::IndicatifInvalide => "account.indicatif_invalide",
            Erreur::TelephoneInvalide => "account.telephone_invalide",
            Erreur::EmailInvalide => "account.email_invalide",
            Erreur::PseudoInvalide => "account.pseudo_invalide",
            Erreur::PseudoPris => "account.pseudo_pris",
            Erreur::IdentifiantPris => "account.identifiant_pris",
            Erreur::IdentiteDejaRattachee => "account.identite_deja_rattachee",
            Erreur::IdentiteInvalide => "account.identite_invalide",
            Erreur::NaissanceInvalide => "account.naissance_invalide",
            Erreur::NaissanceRequise => "account.naissance_requise",
            Erreur::AgeInsuffisant { .. } => "account.age_insuffisant",
            Erreur::PolitiqueInvalide => "account.politique_invalide",
            Erreur::CodeIncorrect { .. } => "account.code_incorrect",
            Erreur::CodeExpire => "account.code_expire",
            Erreur::EssaisEpuises => "account.essais_epuises",
            Erreur::ChallengeClos => "account.challenge_clos",
            Erreur::ChallengeInconnu => "account.challenge_inconnu",
            Erreur::TicketInconnu => "account.ticket_inconnu",
            Erreur::TicketDejaUtilise => "account.ticket_deja_utilise",
            Erreur::TicketExpire => "account.ticket_expire",
            Erreur::CleAppareilInvalide => "account.cle_appareil_invalide",
            Erreur::AppareilDejaLie => "account.appareil_deja_lie",
            Erreur::AppareilInconnu => "account.appareil_inconnu",
            Erreur::CompteInconnu => "account.compte_inconnu",
            Erreur::CompteInactif => "account.compte_inactif",
            Erreur::TransitionInvalide => "account.transition_invalide",
            Erreur::ProfilVersionInconnue(_) => "account.profil_version_inconnue",
            Erreur::ProfilIllisible(_) => "account.profil_illisible",
            Erreur::ProfilContientSecret(_) => "account.profil_contient_secret",
            Erreur::ConflitVersion { .. } => "account.conflit_version",
            Erreur::DroitInconnu => "account.droit_inconnu",
            Erreur::IdentiteInconnue => "account.identite_inconnue",
            Erreur::InvitationInvalide => "account.invitation_invalide",
            Erreur::DernierAdmin => "account.dernier_admin",
            Erreur::ConditionsNonAcceptees => "account.conditions_non_acceptees",
            Erreur::AbonnementRequis => "account.abonnement_requis",
            Erreur::ConditionsDejaPubliees => "account.conditions_deja_publiees",
            Erreur::ConditionsInconnues => "account.conditions_inconnues",
            Erreur::Stockage(_) => "account.stockage",
        }
    }
}

pub type Resultat<T> = Result<T, Erreur>;

/// Comparaison en temps constant (longueurs publiques).
pub(crate) fn egal_temps_constant(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}
