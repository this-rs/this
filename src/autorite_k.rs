//! Autorité d'identité logique K — source DURABLE et INDÉPENDANTE de la
//! référence résolue, de la classe et du contenu.
//!
//! K est l'identité LOGIQUE de l'opération (taxonomie K/F/V/G/E/B) :
//!   - **persistée avant publication** (le record OBRR la porte, et cette
//!     autorité persiste elle-même son état sur un médium durable) ;
//!   - **stable entre tentatives d'une même opération** : le consommateur
//!     RÉUTILISE le K émis pour un rejeu ou une re-tentative, il ne ré-émet pas ;
//!   - **distincte entre opérations indépendantes** : chaque émission incrémente
//!     un compteur monotone persisté ;
//!   - **indépendante de la classe et du contenu** : K n'est jamais dérivé de la
//!     définition, des effets, ni de la référence.
//!
//! Cette autorité vit HORS du `SubstrateStore` et ne sait rien de la référence
//! qui sera résolue : aucune circularité entre K et la référence.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// Séquence inter-processus : désambiguïse deux identités fraîches émises dans
/// la même nanoseconde par le même processus. Distinctness, pas un secret.
static SEQUENCE_IDENTITE: AtomicU64 = AtomicU64::new(0);

/// Autorité d'identité logique K, persistée sur un médium durable.
pub struct AutoriteK {
    chemin: PathBuf,
    identite: String,
    compteur: u64,
}

/// Identité fraîche d'autorité — NON cryptographique. K est une identité
/// LOGIQUE (ni un secret, ni une empreinte de contenu) : la distinctness vient
/// du temps + pid + séquence, puis est PERSISTÉE (durable, stable). `DefaultHasher`
/// est proscrit comme empreinte durable ; ceci n'est pas une empreinte.
fn identite_fraiche() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let seq = SEQUENCE_IDENTITE.fetch_add(1, Ordering::Relaxed) as u128;
    format!("{:032x}:{:08x}:{:04x}", now, pid, seq)
}

impl AutoriteK {
    /// Ouvre l'autorité sur un fichier durable : restaure identité + compteur,
    /// ou initialise une identité fraîche si le fichier n'existe pas encore.
    /// Une identité déjà persistée n'est JAMAIS régénérée (durabilité).
    pub fn ouvrir(chemin: PathBuf) -> std::io::Result<AutoriteK> {
        if let Ok(contenu) = std::fs::read_to_string(&chemin) {
            let mut identite = None;
            let mut compteur = None;
            for ligne in contenu.lines() {
                if let Some(rest) = ligne.strip_prefix("identite:") {
                    identite = Some(rest.trim().to_string());
                } else if let Some(rest) = ligne.strip_prefix("compteur:") {
                    compteur = rest.trim().parse::<u64>().ok();
                }
            }
            if let (Some(identite), Some(compteur)) = (identite, compteur) {
                return Ok(AutoriteK {
                    chemin,
                    identite,
                    compteur,
                });
            }
            // Fichier illisible/incomplet : on repart d'une identité fraîche
            // (un K émis reste un identifiant distinct, jamais réutilisé).
        }
        let autorite = AutoriteK {
            identite: identite_fraiche(),
            compteur: 0,
            chemin,
        };
        autorite.persister()?;
        Ok(autorite)
    }

    /// Émet un K pour une NOUVELLE opération — distinct de tout K émis
    /// précédemment par cette autorité. Pour un rejeu ou une re-tentative de la
    /// MÊME opération, le consommateur RÉUTILISE le K émis (il ne ré-émet pas).
    pub fn emettre(&mut self) -> std::io::Result<String> {
        let k = format!("{}-{}", self.identite, self.compteur);
        self.compteur += 1;
        self.persister()?;
        Ok(k)
    }

    /// L'identité durable de cette autorité (distincte entre autorités).
    pub fn identite(&self) -> &str {
        &self.identite
    }

    /// Le nombre d'opérations déjà émises (la valeur du prochain `emettre`).
    pub fn compteur(&self) -> u64 {
        self.compteur
    }

    fn persister(&self) -> std::io::Result<()> {
        if let Some(parent) = self.chemin.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(
            &self.chemin,
            format!("identite:{}\ncompteur:{}\n", self.identite, self.compteur),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let mut d = std::env::temp_dir();
        d.push(format!(
            "autorite_k_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        d
    }

    #[test]
    fn identite_durable_et_compteur_monotone() {
        let d = dir("durabilite");
        let chemin = d.join("autorite.k");
        let mut ak = AutoriteK::ouvrir(chemin.clone()).expect("ouverture");
        let identite = ak.identite().to_string();
        let k0 = ak.emettre().expect("émission 0");
        let k1 = ak.emettre().expect("émission 1");
        assert_ne!(k0, k1, "deux opérations → deux K distincts");
        assert_eq!(ak.compteur(), 2, "compteur incrémenté deux fois");

        // Réouverture : identité RESTAURÉE (durable), compteur RESTAURÉ.
        let mut relu = AutoriteK::ouvrir(chemin).expect("réouverture");
        assert_eq!(
            relu.identite(),
            identite,
            "identité durable, jamais régénérée"
        );
        assert_eq!(relu.compteur(), 2, "compteur restauré");
        let k2 = relu.emettre().expect("émission après réouverture");
        assert_ne!(k2, k0);
        assert_ne!(k2, k1);

        let _ = std::fs::remove_dir_all(&d);
    }
}
