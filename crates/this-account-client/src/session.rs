//! La session et son stockage.
//!
//! Les jetons ne quittent jamais la coquille. Le stockage ne voit que des octets opaques :
//! le format de la [`Session`] reste privé à ce crate, et aucun type public ne porte un
//! jeton sérialisable.
//!
//! - Apple (macOS, iOS) : [`TrousseauApple`], le trousseau du système
//!   (`security-framework`, mot de passe générique), comme `forge-session` dans l'Atelier.
//! - Ailleurs : [`SessionMemoire`], en mémoire du processus seulement, jamais sur le disque.
//!   On se reconnecte au lancement (fail-closed).

use std::fmt;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Un secret (jeton d'accès, de rafraîchissement, ticket d'inscription).
///
/// `Debug` masque la valeur ; aucun `Display`. Il ne sort du crate que par
/// [`crate::JetonService::valeur`], à l'usage de la coquille.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Secret(String);

impl Secret {
    pub(crate) fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// La session d'un appareil connecté. Sérialisée uniquement vers le stockage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Session {
    pub access_token: Secret,
    pub refresh_token: Secret,
    /// Expiration du jeton d'accès, en millisecondes Unix (horloge du client).
    pub expire_a_ms: i64,
    pub compte_id: String,
    pub pseudo: String,
    pub appareil_id: String,
}

impl Session {
    pub(crate) fn en_octets(&self) -> Vec<u8> {
        // Sérialiser une structure de chaînes et d'entiers ne peut pas échouer.
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub(crate) fn depuis_octets(octets: &[u8]) -> Option<Self> {
        serde_json::from_slice(octets).ok()
    }
}

/// Erreur d'un stockage de session.
#[derive(Debug, thiserror::Error)]
#[error("stockage de session : {0}")]
pub struct ErreurStockage(pub String);

/// Où la session est gardée. Les octets sont opaques pour l'implémentation.
pub trait StockageSession: Send + Sync {
    fn lire(&self) -> Result<Option<Vec<u8>>, ErreurStockage>;
    fn ecrire(&self, octets: &[u8]) -> Result<(), ErreurStockage>;
    fn effacer(&self) -> Result<(), ErreurStockage>;
}

/// En mémoire du processus seulement : jamais sur le disque.
#[derive(Default)]
pub struct SessionMemoire(Mutex<Option<Vec<u8>>>);

impl SessionMemoire {
    pub fn new() -> Self {
        Self::default()
    }
}

impl StockageSession for SessionMemoire {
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

/// Le trousseau Apple (macOS et iOS) : un mot de passe générique `(service, compte)`.
///
/// `service` est l'espace de l'app (dans l'Atelier, `espace_trousseau()`), `compte` le nom
/// de l'entrée (par défaut [`COMPTE_TROUSSEAU`]).
#[cfg(target_vendor = "apple")]
pub struct TrousseauApple {
    service: String,
    compte: String,
}

/// Le nom de l'entrée du trousseau par défaut.
pub const COMPTE_TROUSSEAU: &str = "account-session";

#[cfg(target_vendor = "apple")]
impl TrousseauApple {
    pub fn new(service: impl Into<String>, compte: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            compte: compte.into(),
        }
    }
}

#[cfg(target_vendor = "apple")]
impl StockageSession for TrousseauApple {
    fn lire(&self) -> Result<Option<Vec<u8>>, ErreurStockage> {
        use security_framework::passwords::get_generic_password;
        // errSecItemNotFound : pas de session, ce n'est pas une erreur.
        const INTROUVABLE: i32 = -25300;
        match get_generic_password(&self.service, &self.compte) {
            Ok(o) => Ok(Some(o)),
            Err(e) if e.code() == INTROUVABLE => Ok(None),
            Err(e) => Err(ErreurStockage(format!("trousseau : {e}"))),
        }
    }

    fn ecrire(&self, octets: &[u8]) -> Result<(), ErreurStockage> {
        security_framework::passwords::set_generic_password(&self.service, &self.compte, octets)
            .map_err(|e| ErreurStockage(format!("trousseau : {e}")))
    }

    fn effacer(&self) -> Result<(), ErreurStockage> {
        const INTROUVABLE: i32 = -25300;
        match security_framework::passwords::delete_generic_password(&self.service, &self.compte) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == INTROUVABLE => Ok(()),
            Err(e) => Err(ErreurStockage(format!("trousseau : {e}"))),
        }
    }
}

/// Le stockage de la plateforme : le trousseau sur Apple, la mémoire ailleurs.
pub fn stockage_par_defaut(service: &str) -> Box<dyn StockageSession> {
    #[cfg(target_vendor = "apple")]
    {
        Box::new(TrousseauApple::new(service, COMPTE_TROUSSEAU))
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        let _ = service;
        Box::new(SessionMemoire::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_debug_d_une_session_ne_montre_aucun_jeton() {
        let s = Session {
            access_token: Secret::new("acces-tres-secret"),
            refresh_token: Secret::new("refresh-tres-secret"),
            expire_a_ms: 1,
            compte_id: "c".into(),
            pseudo: "p".into(),
            appareil_id: "a".into(),
        };
        let d = format!("{s:?}");
        assert!(!d.contains("tres-secret"), "{d}");
        let relue = Session::depuis_octets(&s.en_octets()).unwrap();
        assert_eq!(relue.access_token, s.access_token);
    }

    /// Aller-retour dans le VRAI trousseau de l'utilisateur. Ignoré par défaut : il écrit
    /// dans le trousseau de session (et la CI n'en a pas de déverrouillé).
    #[cfg(target_vendor = "apple")]
    #[test]
    #[ignore = "écrit dans le trousseau réel ; lancer à la main sur un Mac"]
    fn aller_retour_dans_le_trousseau_apple() {
        let t = TrousseauApple::new("dev.thisrs.account-client.test", "session-test");
        t.effacer().unwrap();
        assert!(t.lire().unwrap().is_none());
        t.ecrire(b"octets").unwrap();
        assert_eq!(t.lire().unwrap().as_deref(), Some(&b"octets"[..]));
        t.effacer().unwrap();
        assert!(t.lire().unwrap().is_none());
    }
}
