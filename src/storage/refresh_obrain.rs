//! Store obrain des refresh tokens et révocations du STS (C1b).
//!
//! Implémente [`RefreshStore`] sur un `ObrainStore` dédié, pour que les
//! familles de refresh, la détection de réutilisation et les révocations de
//! jetons d'accès **survivent au redémarrage** (le store en mémoire les perdait :
//! un refresh consommé redevenait valide après un redémarrage).
//!
//! # Forme
//!
//! - nœud `StsRefreshLink` par maillon : `token_hash` (le **haché** SHA-256,
//!   jamais le jeton) et `record` (le [`RefreshRecord`] en JSON) ;
//! - nœud `StsRevokedJti` par révocation : `jti`, `expires_at`.
//!
//! Un cache mémoire (haché → nœud + maillon) est reconstruit à l'ouverture et
//! tenu à jour en écriture-traversante ; chaque mutation est suivie d'un
//! `commit_wal`. Un `Mutex` unique sérialise lecture-décision-écriture : la
//! rotation est atomique dans le processus, et le store est ouvert en écrivain
//! exclusif ([`ObrainStore::open`]), donc aucun autre processus n'écrit.
//!
//! Les entrées échues sont **supprimées** par `purge_expired` : le store est
//! borné par le nombre de sessions et de révocations vivantes.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Context, Result, anyhow};
use obrain_common::types::{NodeId, Value as ObrainValue};
use uuid::Uuid;

use super::obrain::ObrainStore;
use crate::core::auth::refresh_store::{RefreshRecord, RefreshStore, Rotation, rotation_verdict};

/// Label des maillons de refresh.
pub const LABEL_REFRESH: &str = "StsRefreshLink";
/// Label des révocations de jetons d'accès.
pub const LABEL_REVOKED_JTI: &str = "StsRevokedJti";

#[derive(Default)]
struct Cache {
    records: HashMap<String, (NodeId, RefreshRecord)>,
    jtis: HashMap<String, (NodeId, i64)>,
}

/// Le store de refresh persistant.
pub struct ObrainRefreshStore {
    store: Arc<ObrainStore>,
    cache: Mutex<Cache>,
}

impl ObrainRefreshStore {
    /// Ouvre (ou crée) le store à `chemin` et recharge le cache.
    pub fn ouvrir(chemin: &Path) -> Result<Self> {
        if let Some(parent) = chemin.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("création de {}", parent.display()))?;
        }
        let store = ObrainStore::open(chemin)
            .with_context(|| format!("ouverture du store de refresh {}", chemin.display()))?;
        Self::depuis_store(store)
    }

    /// Construit le store sur un `ObrainStore` déjà ouvert (couture de test).
    pub fn depuis_store(store: Arc<ObrainStore>) -> Result<Self> {
        let this = Self {
            store,
            cache: Mutex::new(Cache::default()),
        };
        this.recharger()?;
        Ok(this)
    }

    /// Rebalaye les nœuds et reconstruit le cache.
    fn recharger(&self) -> Result<()> {
        let magasin = self.store.active_store();
        let session = self.store.session();
        let mut cache = self.lock()?;
        cache.records.clear();
        cache.jtis.clear();
        for node_id in magasin.nodes_by_label(LABEL_REFRESH) {
            let Some(noeud) = session.get_node(node_id) else {
                continue;
            };
            let Some(json) = noeud
                .get_property("record")
                .and_then(|v| v.as_str().map(String::from))
            else {
                continue;
            };
            match serde_json::from_str::<RefreshRecord>(&json) {
                Ok(record) => {
                    cache
                        .records
                        .insert(record.token_hash.clone(), (node_id, record));
                }
                Err(e) => tracing::warn!(?node_id, "maillon de refresh illisible : {e}"),
            }
        }
        for node_id in magasin.nodes_by_label(LABEL_REVOKED_JTI) {
            let Some(noeud) = session.get_node(node_id) else {
                continue;
            };
            let jti = noeud
                .get_property("jti")
                .and_then(|v| v.as_str().map(String::from));
            let exp = noeud.get_property("expires_at").and_then(|v| v.as_int64());
            if let (Some(jti), Some(exp)) = (jti, exp) {
                cache.jtis.insert(jti, (node_id, exp));
            }
        }
        Ok(())
    }

    fn lock(&self) -> Result<MutexGuard<'_, Cache>> {
        self.cache
            .lock()
            .map_err(|_| anyhow!("store de refresh : verrou empoisonné"))
    }

    fn create_record(&self, record: &RefreshRecord) -> Result<NodeId> {
        self.store.check_write()?;
        let json = serde_json::to_string(record)?;
        let session = self.store.session();
        Ok(session.create_node_with_props(
            &[LABEL_REFRESH],
            vec![
                ("token_hash", ObrainValue::from(record.token_hash.as_str())),
                ("record", ObrainValue::from(json.as_str())),
            ],
        ))
    }

    fn write_record(&self, node_id: NodeId, record: &RefreshRecord) -> Result<()> {
        self.store.check_write()?;
        let json = serde_json::to_string(record)?;
        self.store.active_store().set_node_property(
            node_id,
            "record",
            ObrainValue::from(json.as_str()),
        );
        Ok(())
    }

    fn commit(&self) -> Result<()> {
        self.store
            .commit_wal()
            .context("commit_wal du store de refresh")
    }

    /// Révoque les maillons qui satisfont `pred`. Un seul commit.
    fn revoke_where(&self, pred: impl Fn(&RefreshRecord) -> bool) -> Result<u64> {
        let mut cache = self.lock()?;
        let mut n = 0;
        for (node_id, record) in cache.records.values_mut() {
            if !record.revoked && pred(record) {
                record.revoked = true;
                self.write_record(*node_id, record)?;
                n += 1;
            }
        }
        if n > 0 {
            self.commit()?;
        }
        Ok(n)
    }
}

impl RefreshStore for ObrainRefreshStore {
    fn insert(&self, record: RefreshRecord) -> Result<()> {
        let mut cache = self.lock()?;
        let node_id = self.create_record(&record)?;
        self.commit()?;
        cache
            .records
            .insert(record.token_hash.clone(), (node_id, record));
        Ok(())
    }

    fn get(&self, token_hash: &str) -> Result<Option<RefreshRecord>> {
        Ok(self.lock()?.records.get(token_hash).map(|(_, r)| r.clone()))
    }

    fn rotate(&self, token_hash: &str, replacement: RefreshRecord, now: i64) -> Result<Rotation> {
        let mut cache = self.lock()?;
        let Some((node_id, existing)) = cache.records.get(token_hash).cloned() else {
            return Ok(Rotation::Unknown);
        };
        if let Some(refused) = rotation_verdict(&existing, now) {
            return Ok(refused);
        }
        let mut spent = existing;
        spent.used_at = Some(now);
        spent.replaced_by = Some(replacement.token_hash.clone());
        self.write_record(node_id, &spent)?;
        let new_node = self.create_record(&replacement)?;
        self.commit()?;
        cache
            .records
            .insert(token_hash.to_string(), (node_id, spent.clone()));
        cache
            .records
            .insert(replacement.token_hash.clone(), (new_node, replacement));
        Ok(Rotation::Rotated(spent))
    }

    fn revoke_family(&self, family_id: &str) -> Result<u64> {
        self.revoke_where(|r| r.family_id == family_id)
    }

    fn revoke_device(&self, user_id: Uuid, device_id: &str) -> Result<u64> {
        self.revoke_where(|r| r.user_id == user_id && r.device_id.as_deref() == Some(device_id))
    }

    fn revoke_jti(&self, jti: &str, expires_at: i64) -> Result<()> {
        let mut cache = self.lock()?;
        self.store.check_write()?;
        match cache.jtis.get(jti).copied() {
            Some((node_id, exp)) if exp >= expires_at => {
                let _ = node_id;
                return Ok(());
            }
            Some((node_id, _)) => {
                self.store.active_store().set_node_property(
                    node_id,
                    "expires_at",
                    ObrainValue::Int64(expires_at),
                );
                self.commit()?;
                cache.jtis.insert(jti.to_string(), (node_id, expires_at));
            }
            None => {
                let node_id = self.store.session().create_node_with_props(
                    &[LABEL_REVOKED_JTI],
                    vec![
                        ("jti", ObrainValue::from(jti)),
                        ("expires_at", ObrainValue::Int64(expires_at)),
                    ],
                );
                self.commit()?;
                cache.jtis.insert(jti.to_string(), (node_id, expires_at));
            }
        }
        Ok(())
    }

    fn is_jti_revoked(&self, jti: &str) -> Result<bool> {
        Ok(self.lock()?.jtis.contains_key(jti))
    }

    fn purge_expired(&self, now: i64) -> Result<u64> {
        let mut cache = self.lock()?;
        let records: Vec<(String, NodeId)> = cache
            .records
            .iter()
            .filter(|(_, (_, r))| r.expires_at <= now)
            .map(|(h, (n, _))| (h.clone(), *n))
            .collect();
        let jtis: Vec<(String, NodeId)> = cache
            .jtis
            .iter()
            .filter(|(_, (_, exp))| *exp <= now)
            .map(|(j, (n, _))| (j.clone(), *n))
            .collect();
        let total = (records.len() + jtis.len()) as u64;
        if total == 0 {
            return Ok(0);
        }
        self.store.check_write()?;
        let magasin = self.store.active_store();
        for (hash, node_id) in records {
            magasin.delete_node(node_id);
            cache.records.remove(&hash);
        }
        for (jti, node_id) in jtis {
            magasin.delete_node(node_id);
            cache.jtis.remove(&jti);
        }
        self.commit()?;
        Ok(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::auth::refresh_store::conformance;

    fn store_temporaire() -> (tempfile::TempDir, std::path::PathBuf, ObrainRefreshStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let chemin = dir.path().join("refresh.obrain");
        let store = ObrainRefreshStore::ouvrir(&chemin).expect("ouvrir");
        (dir, chemin, store)
    }

    #[test]
    fn conformite_rotation_et_reutilisation() {
        let (_d, _c, store) = store_temporaire();
        conformance::rotation_and_reuse(&store);
    }

    #[test]
    fn conformite_echeance_et_purge() {
        let (_d, _c, store) = store_temporaire();
        conformance::expiry_and_purge(&store);
    }

    #[test]
    fn conformite_appareil() {
        let (_d, _c, store) = store_temporaire();
        conformance::device_revocation(&store);
    }

    /// La famille, la consommation et les révocations survivent au
    /// redémarrage : un refresh consommé avant ne redevient pas valide après.
    #[test]
    fn survit_au_redemarrage() {
        let (_dir, chemin, store) = store_temporaire();
        let user = Uuid::new_v4();
        store
            .insert(conformance::record("h1", "f1", user, i64::MAX))
            .unwrap();
        assert!(matches!(
            store
                .rotate("h1", conformance::record("h2", "f1", user, i64::MAX), 10)
                .unwrap(),
            Rotation::Rotated(_)
        ));
        store.revoke_jti("jti-x", i64::MAX).unwrap();
        drop(store);

        let rouvert = ObrainRefreshStore::ouvrir(&chemin).expect("réouverture");
        assert!(rouvert.is_jti_revoked("jti-x").unwrap());
        // Rejeu du maillon consommé après redémarrage : réutilisation détectée.
        assert!(matches!(
            rouvert
                .rotate("h1", conformance::record("h3", "f1", user, i64::MAX), 11)
                .unwrap(),
            Rotation::Reused(_)
        ));
        assert_eq!(rouvert.revoke_family("f1").unwrap(), 2);
        drop(rouvert);

        let encore = ObrainRefreshStore::ouvrir(&chemin).expect("réouverture");
        assert!(encore.get("h2").unwrap().unwrap().revoked);
    }

    /// Bout en bout : un STS adossé au store obrain, redémarré entre deux
    /// refresh, détecte encore le rejeu et révoque toute la famille.
    #[test]
    fn sts_sur_obrain_rejeu_apres_redemarrage() {
        use crate::core::auth::sts::{IdentiteVerifiee, IssueOptions, StsService};
        use ed25519_dalek::SigningKey;
        use ed25519_dalek::pkcs8::EncodePrivateKey;
        use ed25519_dalek::pkcs8::spki::der::pem::LineEnding;

        let pem = SigningKey::from_bytes(&[5u8; 32])
            .to_pkcs8_pem(LineEnding::LF)
            .unwrap()
            .to_string();
        let dir = tempfile::tempdir().unwrap();
        let chemin = dir.path().join("refresh.obrain");
        let user = Uuid::new_v4();
        let sts_sur = |store: Arc<ObrainRefreshStore>| {
            let sts = StsService::new(&pem, "iss".into())
                .unwrap()
                .with_refresh_store(store);
            sts.register_user("u".into(), "p".into(), user, Uuid::nil(), vec![]);
            sts
        };
        let id = IdentiteVerifiee {
            user_id: user,
            ..Default::default()
        };

        let sts = sts_sur(Arc::new(ObrainRefreshStore::ouvrir(&chemin).unwrap()));
        let premier = sts.issue_for(&id, IssueOptions::default()).unwrap();
        let second = sts.refresh(&premier.refresh_token).unwrap();
        drop(sts);

        let sts = sts_sur(Arc::new(ObrainRefreshStore::ouvrir(&chemin).unwrap()));
        assert!(sts.refresh(&premier.refresh_token).is_err(), "rejeu");
        assert!(
            sts.refresh(&second.refresh_token).is_err(),
            "toute la famille est révoquée"
        );
    }
}
