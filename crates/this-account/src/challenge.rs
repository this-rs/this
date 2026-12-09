//! Vérification de possession d'un identifiant : le challenge (code à 6 chiffres) et le
//! ticket d'inscription à usage unique qu'il délivre.
//!
//! Machine d'états du challenge :
//!
//! ```text
//!            bon code (avant expiration, essais restants)
//!   Emis ─────────────────────────────────────────────▶ Verifie
//!    │  └── mauvais code, dernier essai ───────────────▶ Epuise
//!    └───── expire_le atteint ─────────────────────────▶ Expire
//! ```
//!
//! Le code n'est jamais stocké en clair : seul son haché (SHA-256 avec séparation de domaine,
//! poivre du serveur et identifiant du challenge) est gardé. Il est tiré d'une [`Alea`]
//! injectée, uniformément dans `000000..=999999` (tirage par rejet).

use crate::normalisation::IdentifiantNormalise;
use crate::{Alea, Erreur, Instant, Resultat, egal_temps_constant};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

/// Durée de vie maximale d'un code (10 minutes).
pub const TTL_CODE_MAX_MS: u64 = 10 * 60 * 1000;
/// Nombre maximal d'essais pour un code.
pub const ESSAIS_MAX: u8 = 5;
/// Durée de vie par défaut d'un ticket d'inscription (15 minutes).
pub const TTL_TICKET_DEFAUT_MS: u64 = 15 * 60 * 1000;

const DOMAINE_CODE: &[u8] = b"this-account/v1/code\n";
const DOMAINE_TICKET: &[u8] = b"this-account/v1/ticket\n";

/// Bornes d'un challenge. Ne se construit qu'à l'intérieur des limites de sécurité.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolitiqueChallenge {
    ttl_ms: u64,
    essais_max: u8,
}

impl PolitiqueChallenge {
    /// `ttl_ms` dans `1..=600_000`, `essais_max` dans `1..=5`.
    pub fn new(ttl_ms: u64, essais_max: u8) -> Resultat<Self> {
        if (1..=TTL_CODE_MAX_MS).contains(&ttl_ms) && (1..=ESSAIS_MAX).contains(&essais_max) {
            Ok(Self { ttl_ms, essais_max })
        } else {
            Err(Erreur::PolitiqueInvalide)
        }
    }
    pub fn ttl_ms(&self) -> u64 {
        self.ttl_ms
    }
    pub fn essais_max(&self) -> u8 {
        self.essais_max
    }
}

impl Default for PolitiqueChallenge {
    fn default() -> Self {
        Self {
            ttl_ms: TTL_CODE_MAX_MS,
            essais_max: ESSAIS_MAX,
        }
    }
}

/// Identifiant opaque d'un challenge (128 bits d'aléa, hexadécimal).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ChallengeId(String);

impl ChallengeId {
    pub fn generer(alea: &mut dyn Alea) -> Self {
        let mut o = [0u8; 16];
        alea.remplir(&mut o);
        Self(hex::encode(o))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn depuis(s: impl Into<String>) -> Self {
        Self(s.into())
    }
}

/// Le code en clair, à remettre au canal d'envoi et à rien d'autre. Son `Debug` est masqué.
#[derive(Clone, PartialEq, Eq)]
pub struct CodeClair(String);

impl CodeClair {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for CodeClair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CodeClair(******)")
    }
}

/// L'état d'un challenge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EtatChallenge {
    Emis,
    Verifie,
    Expire,
    Epuise,
}

/// Un challenge de vérification, tel qu'il est stocké.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Challenge {
    pub id: ChallengeId,
    pub identifiant: IdentifiantNormalise,
    /// SHA-256 hexadécimal du code (voir le module).
    pub hache: String,
    pub emis_le: Instant,
    pub expire_le: Instant,
    pub essais: u8,
    pub essais_max: u8,
    pub etat: EtatChallenge,
}

fn tirer_code(alea: &mut dyn Alea) -> String {
    // 4_294_000_000 est le plus grand multiple de 10^6 sous 2^32 : rejet au-delà.
    const LIMITE: u32 = 4_294_000_000;
    loop {
        let mut o = [0u8; 4];
        alea.remplir(&mut o);
        let n = u32::from_le_bytes(o);
        if n < LIMITE {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

fn hacher_code(poivre: &[u8], id: &ChallengeId, code: &str) -> String {
    let mut h = Sha256::new();
    h.update(DOMAINE_CODE);
    h.update((poivre.len() as u64).to_le_bytes());
    h.update(poivre);
    h.update(id.as_str().as_bytes());
    h.update(b":");
    h.update(code.as_bytes());
    hex::encode(h.finalize())
}

impl Challenge {
    /// Émet un challenge pour `identifiant` : rend le challenge (à stocker) et le code en
    /// clair (à envoyer par le canal, jamais dans une réponse).
    pub fn emettre(
        identifiant: IdentifiantNormalise,
        politique: PolitiqueChallenge,
        poivre: &[u8],
        maintenant: Instant,
        alea: &mut dyn Alea,
    ) -> (Self, CodeClair) {
        let id = ChallengeId::generer(alea);
        let code = tirer_code(alea);
        let challenge = Self {
            hache: hacher_code(poivre, &id, &code),
            id,
            identifiant,
            emis_le: maintenant,
            expire_le: maintenant.plus_ms(politique.ttl_ms),
            essais: 0,
            essais_max: politique.essais_max,
            etat: EtatChallenge::Emis,
        };
        (challenge, CodeClair(code))
    }

    /// L'état vu à l'instant `maintenant` (un challenge émis dont l'échéance est passée est
    /// expiré, même si personne ne l'a encore constaté).
    pub fn etat_a(&self, maintenant: Instant) -> EtatChallenge {
        match self.etat {
            EtatChallenge::Emis if maintenant >= self.expire_le => EtatChallenge::Expire,
            e => e,
        }
    }

    pub fn essais_restants(&self) -> u8 {
        self.essais_max.saturating_sub(self.essais)
    }

    /// Soumet un code. Toute soumission sur un challenge ouvert consomme un essai, y compris
    /// une saisie mal formée. Le challenge est modifié en place : l'appelant le persiste
    /// **quel que soit** le résultat (sinon un essai raté ne compterait pas).
    pub fn verifier(&mut self, code: &str, poivre: &[u8], maintenant: Instant) -> Resultat<()> {
        match self.etat_a(maintenant) {
            EtatChallenge::Verifie => return Err(Erreur::ChallengeClos),
            EtatChallenge::Epuise => return Err(Erreur::EssaisEpuises),
            EtatChallenge::Expire => {
                self.etat = EtatChallenge::Expire;
                return Err(Erreur::CodeExpire);
            }
            EtatChallenge::Emis => {}
        }
        if self.essais >= self.essais_max {
            self.etat = EtatChallenge::Epuise;
            return Err(Erreur::EssaisEpuises);
        }
        self.essais += 1;
        let saisi: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        let bien_forme = saisi.len() == 6 && saisi.bytes().all(|b| b.is_ascii_digit());
        let attendu = self.hache.as_bytes();
        if bien_forme
            && egal_temps_constant(hacher_code(poivre, &self.id, &saisi).as_bytes(), attendu)
        {
            self.etat = EtatChallenge::Verifie;
            return Ok(());
        }
        let restants = self.essais_restants();
        if restants == 0 {
            self.etat = EtatChallenge::Epuise;
        }
        Err(Erreur::CodeIncorrect { restants })
    }
}

/// Le secret d'un ticket d'inscription (256 bits, hexadécimal), remis au client une fois.
/// Son `Debug` est masqué ; seul son haché est stocké.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretTicket(String);

impl SecretTicket {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretTicket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretTicket(******)")
    }
}

/// Le ticket d'inscription : preuve, à usage unique, qu'un identifiant a été vérifié.
/// Aucun compte ne se crée sans lui.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketInscription {
    /// SHA-256 hexadécimal du secret : la clé de recherche dans le store.
    pub hache: String,
    pub identifiant: IdentifiantNormalise,
    pub emis_le: Instant,
    pub expire_le: Instant,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utilise_le: Option<Instant>,
}

impl TicketInscription {
    /// Émet un ticket pour un identifiant **déjà vérifié**.
    pub fn emettre(
        identifiant: IdentifiantNormalise,
        maintenant: Instant,
        ttl_ms: u64,
        alea: &mut dyn Alea,
    ) -> (Self, SecretTicket) {
        let mut o = [0u8; 32];
        alea.remplir(&mut o);
        let secret = hex::encode(o);
        let ticket = Self {
            hache: Self::hacher(&secret),
            identifiant,
            emis_le: maintenant,
            expire_le: maintenant.plus_ms(ttl_ms),
            utilise_le: None,
        };
        (ticket, SecretTicket(secret))
    }

    /// Le haché sous lequel un secret présenté est cherché.
    pub fn hacher(secret: &str) -> String {
        let mut h = Sha256::new();
        h.update(DOMAINE_TICKET);
        h.update(secret.trim().as_bytes());
        hex::encode(h.finalize())
    }

    /// Le ticket est-il encore utilisable à cet instant ?
    pub fn controler(&self, maintenant: Instant) -> Resultat<()> {
        if self.utilise_le.is_some() {
            Err(Erreur::TicketDejaUtilise)
        } else if maintenant >= self.expire_le {
            Err(Erreur::TicketExpire)
        } else {
            Ok(())
        }
    }

    /// Consomme le ticket (une seule fois) et rend l'identifiant qu'il prouve.
    pub fn consommer(&mut self, maintenant: Instant) -> Resultat<IdentifiantNormalise> {
        self.controler(maintenant)?;
        self.utilise_le = Some(maintenant);
        Ok(self.identifiant.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::normalisation::Indicatif;
    use crate::test_support::{AleaDeterministe, AleaRejoue};

    const POIVRE: &[u8] = b"poivre-de-test";

    fn tel() -> IdentifiantNormalise {
        IdentifiantNormalise::telephone(Indicatif::new(33).unwrap(), "0612345678").unwrap()
    }

    fn emis(t0: i64) -> (Challenge, CodeClair) {
        Challenge::emettre(
            tel(),
            PolitiqueChallenge::default(),
            POIVRE,
            Instant(t0),
            &mut AleaDeterministe::new(42),
        )
    }

    fn faux(code: &CodeClair) -> String {
        let n: u32 = code.as_str().parse().unwrap();
        format!("{:06}", (n + 1) % 1_000_000)
    }

    #[test]
    fn politique_bornee() {
        assert!(PolitiqueChallenge::new(TTL_CODE_MAX_MS, ESSAIS_MAX).is_ok());
        assert_eq!(
            PolitiqueChallenge::new(TTL_CODE_MAX_MS + 1, 5),
            Err(Erreur::PolitiqueInvalide)
        );
        assert_eq!(
            PolitiqueChallenge::new(60_000, 6),
            Err(Erreur::PolitiqueInvalide)
        );
        assert_eq!(
            PolitiqueChallenge::new(0, 3),
            Err(Erreur::PolitiqueInvalide)
        );
        assert_eq!(
            PolitiqueChallenge::new(60_000, 0),
            Err(Erreur::PolitiqueInvalide)
        );
    }

    #[test]
    fn code_six_chiffres_hache_jamais_stocke_en_clair() {
        let (c, code) = emis(0);
        assert_eq!(code.as_str().len(), 6);
        assert!(code.as_str().bytes().all(|b| b.is_ascii_digit()));
        assert_eq!(c.hache.len(), 64);
        let json = serde_json::to_string(&c).unwrap();
        assert!(
            !json.contains(code.as_str()),
            "le code en clair ne doit pas être stocké"
        );
        assert_eq!(format!("{code:?}"), "CodeClair(******)");
        assert_eq!(c.expire_le, Instant(TTL_CODE_MAX_MS as i64));
    }

    #[test]
    fn le_code_vient_de_l_alea_et_n_est_jamais_fixe() {
        // Aléa rejoué : 123456 (u32 LE) après les 16 octets de l'id.
        let mut octets = vec![0u8; 16];
        octets.extend_from_slice(&123_456u32.to_le_bytes());
        let (_, code) = Challenge::emettre(
            tel(),
            PolitiqueChallenge::default(),
            POIVRE,
            Instant(0),
            &mut AleaRejoue(octets),
        );
        assert_eq!(code.as_str(), "123456");
        // Rejet : une valeur au-delà de la limite est retirée, pas repliée.
        let mut octets = vec![0u8; 16];
        octets.extend_from_slice(&u32::MAX.to_le_bytes());
        octets.extend_from_slice(&7u32.to_le_bytes());
        let (_, code) = Challenge::emettre(
            tel(),
            PolitiqueChallenge::default(),
            POIVRE,
            Instant(0),
            &mut AleaRejoue(octets),
        );
        assert_eq!(code.as_str(), "000007");
        // Deux émissions successives : deux codes différents.
        let mut a = AleaDeterministe::new(9);
        let p = PolitiqueChallenge::default();
        let (_, c1) = Challenge::emettre(tel(), p, POIVRE, Instant(0), &mut a);
        let (_, c2) = Challenge::emettre(tel(), p, POIVRE, Instant(0), &mut a);
        assert_ne!(c1, c2);
    }

    #[test]
    fn bon_code_verifie_puis_clos() {
        let (mut c, code) = emis(0);
        assert_eq!(c.verifier(code.as_str(), POIVRE, Instant(1_000)), Ok(()));
        assert_eq!(c.etat, EtatChallenge::Verifie);
        assert_eq!(
            c.verifier(code.as_str(), POIVRE, Instant(2_000)),
            Err(Erreur::ChallengeClos)
        );
    }

    #[test]
    fn code_expire_refuse() {
        let (mut c, code) = emis(0);
        let apres = Instant(TTL_CODE_MAX_MS as i64);
        assert_eq!(c.etat_a(apres), EtatChallenge::Expire);
        assert_eq!(
            c.verifier(code.as_str(), POIVRE, apres),
            Err(Erreur::CodeExpire)
        );
        assert_eq!(c.etat, EtatChallenge::Expire);
        assert_eq!(c.essais, 0, "un code expiré ne consomme pas d'essai");
    }

    #[test]
    fn sixieme_essai_refuse_meme_avec_le_bon_code() {
        let (mut c, code) = emis(0);
        let mauvais = faux(&code);
        for restants in (0..5u8).rev() {
            assert_eq!(
                c.verifier(&mauvais, POIVRE, Instant(10)),
                Err(Erreur::CodeIncorrect { restants })
            );
        }
        assert_eq!(c.etat, EtatChallenge::Epuise);
        assert_eq!(
            c.verifier(code.as_str(), POIVRE, Instant(20)),
            Err(Erreur::EssaisEpuises)
        );
    }

    #[test]
    fn saisie_mal_formee_consomme_un_essai() {
        let (mut c, code) = emis(0);
        assert_eq!(
            c.verifier("12a", POIVRE, Instant(1)),
            Err(Erreur::CodeIncorrect { restants: 4 })
        );
        // Les espaces sont tolérés (copier-coller « 123 456 »).
        let espace = format!("{} {}", &code.as_str()[..3], &code.as_str()[3..]);
        assert_eq!(c.verifier(&espace, POIVRE, Instant(2)), Ok(()));
    }

    #[test]
    fn le_poivre_compte() {
        let (mut c, code) = emis(0);
        assert!(
            c.verifier(code.as_str(), b"autre-poivre", Instant(1))
                .is_err()
        );
    }

    #[test]
    fn ticket_a_usage_unique() {
        let mut a = AleaDeterministe::new(3);
        let (mut t, secret) = TicketInscription::emettre(tel(), Instant(0), 1_000, &mut a);
        assert_eq!(TicketInscription::hacher(secret.as_str()), t.hache);
        assert!(!serde_json::to_string(&t).unwrap().contains(secret.as_str()));
        assert_eq!(t.consommer(Instant(10)), Ok(tel()));
        assert_eq!(t.consommer(Instant(20)), Err(Erreur::TicketDejaUtilise));
    }

    #[test]
    fn ticket_expire_refuse() {
        let mut a = AleaDeterministe::new(4);
        let (mut t, _) = TicketInscription::emettre(tel(), Instant(0), 1_000, &mut a);
        assert_eq!(t.consommer(Instant(1_000)), Err(Erreur::TicketExpire));
        assert_eq!(t.utilise_le, None);
    }
}
