//! Normalisation des identifiants : téléphone en E.164, email en minuscules.
//!
//! Le téléphone est normalisé avec l'indicatif **choisi par la personne** (sélecteur de pays
//! de la vue) ; aucun indicatif n'est supposé. Une saisie déjà internationale (`+…` ou
//! `00…`) est prise telle quelle : c'est ce que la personne a tapé.

use crate::{Erreur, Resultat};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Longueur maximale d'un numéro E.164, indicatif compris (UIT-T E.164).
pub const E164_CHIFFRES_MAX: usize = 15;
/// Longueur minimale retenue (indicatif compris) : en deçà, ce n'est pas un numéro joignable.
pub const E164_CHIFFRES_MIN: usize = 7;

/// Un indicatif pays (1 à 3 chiffres, sans `+`), ex. `33`, `1`, `44`, `262`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct Indicatif(u16);

impl Indicatif {
    pub fn new(valeur: u16) -> Resultat<Self> {
        if (1..=999).contains(&valeur) {
            Ok(Self(valeur))
        } else {
            Err(Erreur::IndicatifInvalide)
        }
    }

    /// Lit `"+33"`, `"33"` ou `"0033"`.
    pub fn lire(saisie: &str) -> Resultat<Self> {
        let s = saisie.trim();
        let s = s
            .strip_prefix('+')
            .or_else(|| s.strip_prefix("00"))
            .unwrap_or(s);
        if s.is_empty() || s.len() > 3 || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Erreur::IndicatifInvalide);
        }
        Self::new(s.parse().map_err(|_| Erreur::IndicatifInvalide)?)
    }

    pub fn valeur(self) -> u16 {
        self.0
    }
}

impl TryFrom<u16> for Indicatif {
    type Error = Erreur;
    fn try_from(v: u16) -> Resultat<Self> {
        Self::new(v)
    }
}

impl From<Indicatif> for u16 {
    fn from(i: Indicatif) -> u16 {
        i.0
    }
}

impl fmt::Display for Indicatif {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "+{}", self.0)
    }
}

/// Normalise un numéro en E.164 (`+` suivi de 7 à 15 chiffres).
///
/// - Séparateurs tolérés : espace, `.`, `-`, `(`, `)`. Tout autre caractère est refusé.
/// - Saisie internationale (`+…`, `00…`) : l'indicatif tapé fait foi, `indicatif` est ignoré.
/// - Saisie nationale : un unique `0` de tête (préfixe interurbain) est retiré, puis
///   l'indicatif choisi est préfixé.
pub fn normaliser_telephone(indicatif: Indicatif, saisie: &str) -> Resultat<String> {
    let brut = saisie.trim();
    let mut chiffres = String::with_capacity(brut.len());
    let mut international = false;
    for (i, c) in brut.chars().enumerate() {
        match c {
            '+' if i == 0 => international = true,
            '0'..='9' => chiffres.push(c),
            ' ' | '.' | '-' | '(' | ')' => {}
            _ => return Err(Erreur::TelephoneInvalide),
        }
    }
    if !international && chiffres.starts_with("00") {
        international = true;
        chiffres.drain(..2);
    }
    let complet = if international {
        if chiffres.starts_with('0') {
            return Err(Erreur::TelephoneInvalide);
        }
        chiffres
    } else {
        let national = chiffres.strip_prefix('0').unwrap_or(&chiffres);
        if national.len() < 4 || national.starts_with('0') {
            return Err(Erreur::TelephoneInvalide);
        }
        format!("{}{national}", indicatif.valeur())
    };
    if !(E164_CHIFFRES_MIN..=E164_CHIFFRES_MAX).contains(&complet.len()) {
        return Err(Erreur::TelephoneInvalide);
    }
    Ok(format!("+{complet}"))
}

/// Normalise une adresse email : espaces de bord retirés, **tout** en minuscules, une seule
/// `@`, partie locale ≤ 64, domaine à point, total ≤ 254, aucun espace ni caractère de
/// contrôle.
pub fn normaliser_email(saisie: &str) -> Resultat<String> {
    let s = saisie.trim().to_lowercase();
    if s.len() > 254 || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(Erreur::EmailInvalide);
    }
    let (local, domaine) = s.split_once('@').ok_or(Erreur::EmailInvalide)?;
    let domaine_ok = domaine.contains('.')
        && !domaine.contains('@')
        && !domaine.starts_with('.')
        && !domaine.ends_with('.')
        && !domaine.contains("..");
    if local.is_empty() || local.len() > 64 || !domaine_ok {
        return Err(Erreur::EmailInvalide);
    }
    Ok(s)
}

/// La nature d'un identifiant de connexion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeIdentifiant {
    Phone,
    Email,
}

impl TypeIdentifiant {
    pub fn code(self) -> &'static str {
        match self {
            Self::Phone => "phone",
            Self::Email => "email",
        }
    }
}

/// Un identifiant déjà normalisé. Ne se construit que par les normaliseurs : une valeur de
/// ce type est toujours comparable telle quelle (unicité globale).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct IdentifiantNormalise {
    kind: TypeIdentifiant,
    valeur: String,
}

impl IdentifiantNormalise {
    pub fn telephone(indicatif: Indicatif, saisie: &str) -> Resultat<Self> {
        Ok(Self {
            kind: TypeIdentifiant::Phone,
            valeur: normaliser_telephone(indicatif, saisie)?,
        })
    }

    pub fn email(saisie: &str) -> Resultat<Self> {
        Ok(Self {
            kind: TypeIdentifiant::Email,
            valeur: normaliser_email(saisie)?,
        })
    }

    pub fn kind(&self) -> TypeIdentifiant {
        self.kind
    }

    pub fn valeur(&self) -> &str {
        &self.valeur
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fr() -> Indicatif {
        Indicatif::new(33).unwrap()
    }

    #[test]
    fn national_avec_indicatif_choisi() {
        assert_eq!(
            normaliser_telephone(fr(), "06 12 34 56 78").unwrap(),
            "+33612345678"
        );
        assert_eq!(
            normaliser_telephone(fr(), "6.12.34.56.78").unwrap(),
            "+33612345678"
        );
        let us = Indicatif::lire("+1").unwrap();
        assert_eq!(
            normaliser_telephone(us, "(415) 555-0123").unwrap(),
            "+14155550123"
        );
        let re = Indicatif::lire("262").unwrap();
        assert_eq!(
            normaliser_telephone(re, "0692 12 34 56").unwrap(),
            "+262692123456"
        );
    }

    #[test]
    fn l_indicatif_n_est_jamais_suppose() {
        // Même saisie, deux indicatifs : deux numéros différents.
        let be = Indicatif::new(32).unwrap();
        assert_ne!(
            normaliser_telephone(fr(), "0470123456").unwrap(),
            normaliser_telephone(be, "0470123456").unwrap()
        );
        assert_eq!(
            normaliser_telephone(be, "0470123456").unwrap(),
            "+32470123456"
        );
    }

    #[test]
    fn saisie_internationale_prise_telle_quelle() {
        let uk = Indicatif::new(44).unwrap();
        assert_eq!(
            normaliser_telephone(uk, "+33 6 12 34 56 78").unwrap(),
            "+33612345678"
        );
        assert_eq!(
            normaliser_telephone(uk, "0033612345678").unwrap(),
            "+33612345678"
        );
    }

    #[test]
    fn refus_telephone() {
        for s in [
            "",
            "abc",
            "06 12 a4",
            "+0612345678",
            "+33 6+12",
            "12",
            "0000000",
            "+1234567890123456",
        ] {
            assert_eq!(
                normaliser_telephone(fr(), s),
                Err(Erreur::TelephoneInvalide),
                "{s:?}"
            );
        }
        assert_eq!(Indicatif::new(0), Err(Erreur::IndicatifInvalide));
        assert_eq!(Indicatif::new(1000), Err(Erreur::IndicatifInvalide));
        assert_eq!(Indicatif::lire("+3a"), Err(Erreur::IndicatifInvalide));
    }

    #[test]
    fn email_en_minuscules() {
        assert_eq!(
            normaliser_email("  Theo@Exemple.FR ").unwrap(),
            "theo@exemple.fr"
        );
        for s in [
            "",
            "sans-arobase",
            "a@b",
            "a@@b.fr",
            "@b.fr",
            "a b@c.fr",
            "a@.fr",
            "a@b..fr",
            "a@b.fr.",
        ] {
            assert_eq!(normaliser_email(s), Err(Erreur::EmailInvalide), "{s:?}");
        }
    }

    #[test]
    fn identifiant_normalise_comparable() {
        let a = IdentifiantNormalise::email("A@B.FR").unwrap();
        let b = IdentifiantNormalise::email("a@b.fr").unwrap();
        assert_eq!(a, b);
        assert_eq!(a.kind(), TypeIdentifiant::Email);
    }
}
