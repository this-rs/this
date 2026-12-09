//! Store des jetons de rafraîchissement et des révocations du STS (C1b).
//!
//! # Ce qu'il remplace
//!
//! Jusqu'ici le refresh token était un JWT auto-porté, et la rotation consistait
//! à ajouter son `jti` à un `HashSet` **en mémoire** : perdu au redémarrage (un
//! refresh déjà consommé redevenait valide), croissant sans borne (aucune entrée
//! ne sortait jamais), sans notion d'appareil, et sans détection de réutilisation.
//!
//! # Le modèle
//!
//! Repris de wami (`store/traits/oauth/mod.rs`, `OAuthRefreshStore` :
//! `rotate_refresh_token` atomique, `revoke_refresh_chain` à la réutilisation),
//! adapté au STS :
//!
//! - le refresh token est **opaque** (32 octets aléatoires) ; le store n'en garde
//!   que le **haché** SHA-256 — une fuite du store ne livre aucun jeton
//!   utilisable ;
//! - chaque émission ouvre une **famille** ; chaque rotation y ajoute un maillon.
//!   Une famille est attachée à un **appareil** (`device_id`) quand l'émetteur en
//!   nomme un : une nouvelle émission pour le même appareil révoque l'ancienne ;
//! - un refresh **déjà consommé** présenté à nouveau signe une fuite (le client
//!   légitime a déjà tourné) : **toute la famille** est révoquée ;
//! - les révocations de jetons d'accès (`jti`) portent leur **échéance** et sont
//!   purgées une fois celle-ci passée : la liste est bornée par le nombre de
//!   jetons vivants, pas par l'âge du processus.
//!
//! Deux implémentations : [`MemoryRefreshStore`] (tests, hôtes sans
//! persistance) et `storage::refresh_obrain::ObrainRefreshStore` (feature
//! `obrain`), qui survit au redémarrage.

use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use uuid::Uuid;

/// Un maillon de famille de refresh, tel que persisté.
///
/// Ne contient **jamais** le jeton lui-même : seulement son haché.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RefreshRecord {
    /// SHA-256 du jeton opaque, base64url sans bourrage.
    pub token_hash: String,
    /// La famille : ouverte à l'émission, conservée à chaque rotation.
    pub family_id: String,
    pub user_id: Uuid,
    pub tenant_id: Uuid,
    /// L'appareil auquel la famille est attachée, s'il a été nommé.
    #[serde(default)]
    pub device_id: Option<String>,
    /// L'audience des jetons d'accès que ce refresh rachète.
    pub audience: String,
    /// Les revendications additionnelles (`ext`) reportées à chaque rotation.
    #[serde(default)]
    pub ext: serde_json::Map<String, serde_json::Value>,
    /// Émission (horodatage Unix, secondes).
    pub issued_at: i64,
    /// Échéance (horodatage Unix, secondes).
    pub expires_at: i64,
    /// Posé par une rotation **gagnante** (ou une révocation) — jamais par une
    /// présentation refusée : sinon un jeton expiré passerait pour une fuite.
    #[serde(default)]
    pub used_at: Option<i64>,
    /// Le haché du maillon qui l'a remplacé.
    #[serde(default)]
    pub replaced_by: Option<String>,
    /// Révoqué (famille révoquée, appareil déconnecté, réutilisation).
    #[serde(default)]
    pub revoked: bool,
}

/// Ce qu'une tentative de rotation a trouvé.
#[derive(Debug, Clone, PartialEq)]
pub enum Rotation {
    /// Aucun maillon sous ce haché.
    Unknown,
    /// Rotation accordée : l'ancien maillon (désormais consommé) ; le
    /// remplaçant est persisté.
    Rotated(RefreshRecord),
    /// Maillon déjà consommé : **réutilisation**. Rien n'est persisté ; à
    /// l'appelant de révoquer la famille.
    Reused(RefreshRecord),
    /// Maillon expiré. Rien n'est persisté.
    Expired(RefreshRecord),
    /// Maillon révoqué. Rien n'est persisté.
    Revoked(RefreshRecord),
}

/// Le contrat de persistance des refresh et des révocations du STS.
///
/// Synchrone : le STS l'est, et les deux implémentations aussi.
pub trait RefreshStore: Send + Sync {
    /// Persiste un nouveau maillon (ouverture de famille).
    fn insert(&self, record: RefreshRecord) -> Result<()>;

    /// Lit un maillon sans le consommer.
    fn get(&self, token_hash: &str) -> Result<Option<RefreshRecord>>;

    /// Consomme `token_hash` et persiste `replacement`, **atomiquement**.
    ///
    /// Une seule de deux présentations concurrentes du même jeton peut gagner :
    /// c'est ce qui rend la réutilisation détectable. Sur tout autre résultat
    /// que [`Rotation::Rotated`], rien n'est écrit (en particulier `used_at`
    /// n'est pas posé).
    fn rotate(&self, token_hash: &str, replacement: RefreshRecord, now: i64) -> Result<Rotation>;

    /// Révoque tous les maillons d'une famille. Rend le nombre touché.
    fn revoke_family(&self, family_id: &str) -> Result<u64>;

    /// Révoque toutes les familles d'un utilisateur sur un appareil.
    fn revoke_device(&self, user_id: Uuid, device_id: &str) -> Result<u64>;

    /// Révoque un jeton d'accès par `jti`, jusqu'à `expires_at` (au-delà, le
    /// jeton est expiré de toute façon et l'entrée peut disparaître).
    fn revoke_jti(&self, jti: &str, expires_at: i64) -> Result<()>;

    /// Le `jti` est-il révoqué ?
    fn is_jti_revoked(&self, jti: &str) -> Result<bool>;

    /// Oublie les maillons et révocations dont l'échéance est passée. Rend le
    /// nombre d'entrées retirées.
    fn purge_expired(&self, now: i64) -> Result<u64>;
}

/// La règle de rotation, commune aux implémentations : décide, d'après le
/// maillon trouvé, si la rotation est accordée.
pub(crate) fn rotation_verdict(existing: &RefreshRecord, now: i64) -> Option<Rotation> {
    if existing.revoked {
        return Some(Rotation::Revoked(existing.clone()));
    }
    if existing.used_at.is_some() {
        return Some(Rotation::Reused(existing.clone()));
    }
    if existing.expires_at <= now {
        return Some(Rotation::Expired(existing.clone()));
    }
    None
}

#[derive(Default)]
struct MemoryInner {
    records: HashMap<String, RefreshRecord>,
    revoked_jtis: HashMap<String, i64>,
}

/// Store en mémoire : tests et hôtes sans persistance. Perdu au redémarrage —
/// mais borné (purge à l'échéance) et doté de la même détection de
/// réutilisation que le store persistant.
#[derive(Default)]
pub struct MemoryRefreshStore {
    inner: Mutex<MemoryInner>,
}

impl MemoryRefreshStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, MemoryInner>> {
        self.inner
            .lock()
            .map_err(|_| anyhow!("store de refresh : verrou empoisonné"))
    }

    /// Nombre de maillons et de révocations retenus (observabilité, tests).
    pub fn len(&self) -> usize {
        self.lock()
            .map(|i| i.records.len() + i.revoked_jtis.len())
            .unwrap_or(0)
    }

    /// Vrai si rien n'est retenu.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl RefreshStore for MemoryRefreshStore {
    fn insert(&self, record: RefreshRecord) -> Result<()> {
        self.lock()?
            .records
            .insert(record.token_hash.clone(), record);
        Ok(())
    }

    fn get(&self, token_hash: &str) -> Result<Option<RefreshRecord>> {
        Ok(self.lock()?.records.get(token_hash).cloned())
    }

    fn rotate(&self, token_hash: &str, replacement: RefreshRecord, now: i64) -> Result<Rotation> {
        let mut inner = self.lock()?;
        let Some(existing) = inner.records.get_mut(token_hash) else {
            return Ok(Rotation::Unknown);
        };
        if let Some(refused) = rotation_verdict(existing, now) {
            return Ok(refused);
        }
        existing.used_at = Some(now);
        existing.replaced_by = Some(replacement.token_hash.clone());
        let old = existing.clone();
        inner
            .records
            .insert(replacement.token_hash.clone(), replacement);
        Ok(Rotation::Rotated(old))
    }

    fn revoke_family(&self, family_id: &str) -> Result<u64> {
        let mut inner = self.lock()?;
        let mut n = 0;
        for r in inner.records.values_mut() {
            if r.family_id == family_id && !r.revoked {
                r.revoked = true;
                n += 1;
            }
        }
        Ok(n)
    }

    fn revoke_device(&self, user_id: Uuid, device_id: &str) -> Result<u64> {
        let mut inner = self.lock()?;
        let mut n = 0;
        for r in inner.records.values_mut() {
            if r.user_id == user_id && r.device_id.as_deref() == Some(device_id) && !r.revoked {
                r.revoked = true;
                n += 1;
            }
        }
        Ok(n)
    }

    fn revoke_jti(&self, jti: &str, expires_at: i64) -> Result<()> {
        let mut inner = self.lock()?;
        let entry = inner
            .revoked_jtis
            .entry(jti.to_string())
            .or_insert(expires_at);
        *entry = (*entry).max(expires_at);
        Ok(())
    }

    fn is_jti_revoked(&self, jti: &str) -> Result<bool> {
        Ok(self.lock()?.revoked_jtis.contains_key(jti))
    }

    fn purge_expired(&self, now: i64) -> Result<u64> {
        let mut inner = self.lock()?;
        let before = inner.records.len() + inner.revoked_jtis.len();
        inner.records.retain(|_, r| r.expires_at > now);
        inner.revoked_jtis.retain(|_, exp| *exp > now);
        Ok((before - inner.records.len() - inner.revoked_jtis.len()) as u64)
    }
}

/// Batterie de conformité partagée par les implémentations.
#[cfg(test)]
pub(crate) mod conformance {
    use super::*;

    pub(crate) fn record(hash: &str, family: &str, user: Uuid, exp: i64) -> RefreshRecord {
        RefreshRecord {
            token_hash: hash.to_string(),
            family_id: family.to_string(),
            user_id: user,
            tenant_id: Uuid::nil(),
            device_id: Some("tel-1".into()),
            audience: "account".into(),
            ext: serde_json::Map::new(),
            issued_at: 0,
            expires_at: exp,
            used_at: None,
            replaced_by: None,
            revoked: false,
        }
    }

    pub(crate) fn rotation_and_reuse(store: &dyn RefreshStore) {
        let user = Uuid::new_v4();
        store.insert(record("h1", "f1", user, 1000)).unwrap();
        assert_eq!(
            store
                .rotate("inconnu", record("x", "f1", user, 1000), 10)
                .unwrap(),
            Rotation::Unknown
        );
        let r = store
            .rotate("h1", record("h2", "f1", user, 1000), 10)
            .unwrap();
        assert!(matches!(r, Rotation::Rotated(ref old) if old.used_at == Some(10)));
        assert_eq!(
            store.get("h1").unwrap().unwrap().replaced_by.as_deref(),
            Some("h2")
        );
        // Seconde présentation : réutilisation, rien n'est écrit.
        let r = store
            .rotate("h1", record("h3", "f1", user, 1000), 11)
            .unwrap();
        assert!(matches!(r, Rotation::Reused(_)));
        assert!(store.get("h3").unwrap().is_none());
        // La famille entière tombe.
        assert_eq!(store.revoke_family("f1").unwrap(), 2);
        assert!(matches!(
            store
                .rotate("h2", record("h4", "f1", user, 1000), 12)
                .unwrap(),
            Rotation::Revoked(_)
        ));
    }

    pub(crate) fn expiry_and_purge(store: &dyn RefreshStore) {
        let user = Uuid::new_v4();
        store.insert(record("vieux", "f", user, 5)).unwrap();
        // Expiré : refusé, et `used_at` n'est PAS posé.
        assert!(matches!(
            store
                .rotate("vieux", record("n", "f", user, 50), 6)
                .unwrap(),
            Rotation::Expired(_)
        ));
        assert_eq!(store.get("vieux").unwrap().unwrap().used_at, None);
        store.revoke_jti("jti-court", 5).unwrap();
        store.revoke_jti("jti-long", 500).unwrap();
        assert!(store.is_jti_revoked("jti-court").unwrap());
        assert_eq!(store.purge_expired(6).unwrap(), 2);
        assert!(store.get("vieux").unwrap().is_none());
        assert!(!store.is_jti_revoked("jti-court").unwrap());
        assert!(store.is_jti_revoked("jti-long").unwrap());
    }

    pub(crate) fn device_revocation(store: &dyn RefreshStore) {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        store.insert(record("a1", "fa", a, 1000)).unwrap();
        store.insert(record("b1", "fb", b, 1000)).unwrap();
        assert_eq!(store.revoke_device(a, "tel-1").unwrap(), 1);
        assert!(store.get("a1").unwrap().unwrap().revoked);
        assert!(
            !store.get("b1").unwrap().unwrap().revoked,
            "l'appareil d'un autre reste"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_rotation_and_reuse() {
        conformance::rotation_and_reuse(&MemoryRefreshStore::new());
    }

    #[test]
    fn memory_store_expiry_and_purge() {
        conformance::expiry_and_purge(&MemoryRefreshStore::new());
    }

    #[test]
    fn memory_store_device_revocation() {
        conformance::device_revocation(&MemoryRefreshStore::new());
    }
}
