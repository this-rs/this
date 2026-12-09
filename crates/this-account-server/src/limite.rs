//! Limitation de débit : fenêtres fixes par clé (`id:<identifiant>`, `ip:<adresse>`).
//!
//! Les compteurs vivent en mémoire : un redémarrage les remet à zéro. C'est assumé — ce
//! sont des compteurs de courte durée, pas des données ; les bornes qui protègent le code
//! lui-même (TTL ≤ 10 min, ≤ 5 essais) sont, elles, persistées dans le challenge.

use std::collections::HashMap;
use std::sync::Mutex;

use this_account::Instant;

/// Une règle : au plus `max` événements par fenêtre de `fenetre_ms`.
#[derive(Debug, Clone, Copy)]
pub struct Regle {
    pub max: u32,
    pub fenetre_ms: u64,
}

impl Regle {
    pub const fn new(max: u32, fenetre_ms: u64) -> Self {
        Self { max, fenetre_ms }
    }
}

/// Les règles du serveur.
#[derive(Debug, Clone, Copy)]
pub struct Regles {
    /// `/auth/start` par identifiant.
    pub start_par_identifiant: Regle,
    /// Délai minimal entre deux envois au même identifiant (renvoi imposé par le serveur).
    pub renvoi_ms: u64,
    /// `/auth/start` par IP.
    pub start_par_ip: Regle,
    /// `/auth/verify` et `/auth/signup` par IP.
    pub verify_par_ip: Regle,
    /// `/auth/verify` par identifiant.
    pub verify_par_identifiant: Regle,
    /// `/username-available` par IP.
    pub pseudo_par_ip: Regle,
}

const QUINZE_MIN: u64 = 15 * 60 * 1000;

impl Default for Regles {
    fn default() -> Self {
        Self {
            start_par_identifiant: Regle::new(5, QUINZE_MIN),
            renvoi_ms: 30_000,
            start_par_ip: Regle::new(20, QUINZE_MIN),
            verify_par_ip: Regle::new(30, QUINZE_MIN),
            verify_par_identifiant: Regle::new(10, QUINZE_MIN),
            pseudo_par_ip: Regle::new(60, 60_000),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Fenetre {
    debut: Instant,
    compte: u32,
    dernier: Instant,
}

/// Le limiteur.
#[derive(Default)]
pub struct Limiteur(Mutex<HashMap<String, Fenetre>>);

impl Limiteur {
    pub fn new() -> Self {
        Self::default()
    }

    /// Compte un événement pour `cle`. `Err(attente_ms)` si la règle est dépassée (l'événement
    /// n'est alors pas compté).
    pub fn passer(&self, cle: &str, regle: Regle, maintenant: Instant) -> Result<(), u64> {
        let mut m = self.0.lock().map_err(|_| regle.fenetre_ms)?;
        // Ménage opportuniste : les fenêtres closes depuis longtemps.
        if m.len() > 10_000 {
            m.retain(|_, f| maintenant.0 - f.debut.0 < (regle.fenetre_ms as i64) * 4);
        }
        let f = m.entry(cle.to_string()).or_insert(Fenetre {
            debut: maintenant,
            compte: 0,
            dernier: maintenant,
        });
        let ecoule = (maintenant.0 - f.debut.0).max(0) as u64;
        if ecoule >= regle.fenetre_ms {
            *f = Fenetre {
                debut: maintenant,
                compte: 0,
                dernier: maintenant,
            };
        }
        if f.compte >= regle.max {
            return Err(regle.fenetre_ms.saturating_sub(ecoule).max(1));
        }
        f.compte += 1;
        f.dernier = maintenant;
        Ok(())
    }

    /// Délai minimal entre deux événements pour `cle` : `Err(attente_ms)` si trop tôt.
    /// Compte l'événement quand il passe.
    pub fn espacer(&self, cle: &str, delai_ms: u64, maintenant: Instant) -> Result<(), u64> {
        let mut m = self.0.lock().map_err(|_| delai_ms)?;
        let cle = format!("espace:{cle}");
        if let Some(f) = m.get(&cle) {
            let ecoule = (maintenant.0 - f.dernier.0).max(0) as u64;
            if ecoule < delai_ms {
                return Err(delai_ms - ecoule);
            }
        }
        m.insert(
            cle,
            Fenetre {
                debut: maintenant,
                compte: 1,
                dernier: maintenant,
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fenetre_et_espacement() {
        let l = Limiteur::new();
        let r = Regle::new(2, 1000);
        assert!(l.passer("a", r, Instant(0)).is_ok());
        assert!(l.passer("a", r, Instant(10)).is_ok());
        assert_eq!(l.passer("a", r, Instant(20)), Err(980));
        assert!(l.passer("b", r, Instant(20)).is_ok());
        assert!(l.passer("a", r, Instant(1000)).is_ok());
        assert!(l.espacer("x", 100, Instant(0)).is_ok());
        assert_eq!(l.espacer("x", 100, Instant(40)), Err(60));
        assert!(l.espacer("x", 100, Instant(100)).is_ok());
    }
}
