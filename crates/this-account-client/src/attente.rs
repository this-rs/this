//! La file des modifications de profil faites sans réseau, ou en conflit.
//!
//! Une seule écriture en attente à la fois. Un profil est un document entier : la plus
//! récente modification remplace la précédente, et la révision de base reste celle sur
//! laquelle la PREMIÈRE modification a été faite (c'est elle que le serveur doit confronter).
//!
//! Elle est gardée par [`StockageAttente`], pas en mémoire seule, pour survivre à un
//! redémarrage : une modification faite hors ligne ne doit pas disparaître en silence. La
//! coquille fournit un stockage durable ; [`AttenteMemoire`] n'est qu'un défaut de test.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::session::ErreurStockage;

/// Une modification de profil pas encore acquittée par le serveur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct EcritureEnAttente {
    /// Le profil complet, tel que la personne l'a réglé.
    pub profil: Value,
    /// La révision sur laquelle la modification a été faite (`None` : aucun profil encore).
    pub revision: Option<u64>,
    /// Le serveur a une version plus récente : rien n'a été écrasé, la personne doit trancher.
    #[serde(default)]
    pub conflit: bool,
}

impl EcritureEnAttente {
    pub(crate) fn en_octets(&self) -> Vec<u8> {
        // Sérialiser un objet JSON construit ici ne peut pas échouer.
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub(crate) fn depuis_octets(octets: &[u8]) -> Option<Self> {
        serde_json::from_slice(octets).ok()
    }
}

/// Où la file est gardée. Les octets sont opaques pour l'implémentation.
pub trait StockageAttente: Send + Sync {
    fn lire(&self) -> Result<Option<Vec<u8>>, ErreurStockage>;
    fn ecrire(&self, octets: &[u8]) -> Result<(), ErreurStockage>;
    fn effacer(&self) -> Result<(), ErreurStockage>;
}

/// En mémoire du processus : une modification en attente disparaît au redémarrage.
#[derive(Default)]
pub struct AttenteMemoire(Mutex<Option<Vec<u8>>>);

impl StockageAttente for AttenteMemoire {
    fn lire(&self) -> Result<Option<Vec<u8>>, ErreurStockage> {
        self.0
            .lock()
            .map(|g| g.clone())
            .map_err(|_| ErreurStockage("verrou empoisonné".into()))
    }

    fn ecrire(&self, octets: &[u8]) -> Result<(), ErreurStockage> {
        *self
            .0
            .lock()
            .map_err(|_| ErreurStockage("verrou empoisonné".into()))? = Some(octets.to_vec());
        Ok(())
    }

    fn effacer(&self) -> Result<(), ErreurStockage> {
        *self
            .0
            .lock()
            .map_err(|_| ErreurStockage("verrou empoisonné".into()))? = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aller_retour_et_conflit_par_defaut_faux() {
        let e = EcritureEnAttente {
            profil: json!({"version": 1}),
            revision: Some(3),
            conflit: false,
        };
        assert_eq!(EcritureEnAttente::depuis_octets(&e.en_octets()), Some(e));
        // Une file ancienne, sans le champ `conflit`, se relit comme une attente simple.
        let ancienne = br#"{"profil":{"version":1},"revision":null}"#;
        let lue = EcritureEnAttente::depuis_octets(ancienne).unwrap();
        assert!(!lue.conflit && lue.revision.is_none());
    }

    #[test]
    fn la_memoire_efface_vraiment() {
        let m = AttenteMemoire::default();
        assert_eq!(m.lire().unwrap(), None);
        m.ecrire(b"x").unwrap();
        assert_eq!(m.lire().unwrap(), Some(b"x".to_vec()));
        m.effacer().unwrap();
        assert_eq!(m.lire().unwrap(), None);
    }
}
