//! Règles pures : pseudo et âge minimal.

use crate::{Erreur, Resultat};
use chrono::{Datelike, NaiveDate};

pub const PSEUDO_MIN: usize = 3;
pub const PSEUDO_MAX: usize = 30;

/// Normalise puis valide un pseudo : espaces de bord et `@` de tête retirés, minuscules
/// ASCII ; le résultat doit vérifier `^[a-z0-9_]{3,30}$`. Aucun caractère n'est translittéré
/// en silence : `é` est refusé, pas changé en `e`.
pub fn normaliser_pseudo(saisie: &str) -> Resultat<String> {
    let s = saisie.trim();
    let s = s.strip_prefix('@').unwrap_or(s).to_ascii_lowercase();
    let longueur_ok = (PSEUDO_MIN..=PSEUDO_MAX).contains(&s.len());
    let alphabet_ok = s
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if longueur_ok && alphabet_ok {
        Ok(s)
    } else {
        Err(Erreur::PseudoInvalide)
    }
}

/// L'âge révolu, en années, à la date `aujourdhui`. `None` si la naissance est dans le futur.
pub fn age_revolu(naissance: NaiveDate, aujourdhui: NaiveDate) -> Option<u32> {
    if naissance > aujourdhui {
        return None;
    }
    let mut age = aujourdhui.year() - naissance.year();
    if (aujourdhui.month(), aujourdhui.day()) < (naissance.month(), naissance.day()) {
        age -= 1;
    }
    u32::try_from(age).ok()
}

/// Vérifie la date de naissance contre l'âge minimal configuré (`None` = pas de minimum).
///
/// Une naissance future, ou à plus de 130 ans, est invalide.
pub fn verifier_naissance(
    naissance: NaiveDate,
    aujourdhui: NaiveDate,
    age_minimal: Option<u8>,
) -> Resultat<()> {
    let age = age_revolu(naissance, aujourdhui).ok_or(Erreur::NaissanceInvalide)?;
    if age > 130 {
        return Err(Erreur::NaissanceInvalide);
    }
    match age_minimal {
        Some(minimum) if age < u32::from(minimum) => Err(Erreur::AgeInsuffisant { minimum }),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(a: i32, m: u32, j: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(a, m, j).unwrap()
    }

    #[test]
    fn pseudo_normalise() {
        assert_eq!(normaliser_pseudo("  @Theo_42 ").unwrap(), "theo_42");
        assert_eq!(normaliser_pseudo("abc").unwrap(), "abc");
        assert_eq!(normaliser_pseudo(&"a".repeat(30)).unwrap(), "a".repeat(30));
    }

    #[test]
    fn pseudo_refuse() {
        for s in [
            "",
            "ab",
            "a b c",
            "théo",
            "theo-42",
            "theo.42",
            "@@abc",
            &"a".repeat(31),
        ] {
            assert_eq!(normaliser_pseudo(s), Err(Erreur::PseudoInvalide), "{s:?}");
        }
    }

    #[test]
    fn age_minimal_configurable() {
        let auj = d(2026, 12, 9);
        assert_eq!(verifier_naissance(d(2013, 12, 9), auj, Some(13)), Ok(()));
        assert_eq!(
            verifier_naissance(d(2013, 12, 10), auj, Some(13)),
            Err(Erreur::AgeInsuffisant { minimum: 13 })
        );
        assert_eq!(verifier_naissance(d(2020, 1, 1), auj, None), Ok(()));
        assert_eq!(
            verifier_naissance(d(2027, 1, 1), auj, None),
            Err(Erreur::NaissanceInvalide)
        );
        assert_eq!(
            verifier_naissance(d(1850, 1, 1), auj, None),
            Err(Erreur::NaissanceInvalide)
        );
        // Né un 29 février : 18 ans révolus le 1er mars.
        assert_eq!(age_revolu(d(2008, 2, 29), d(2026, 2, 28)), Some(17));
        assert_eq!(age_revolu(d(2008, 2, 29), d(2026, 3, 1)), Some(18));
    }
}
