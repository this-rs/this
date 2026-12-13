//! Les versions d'une affirmation forment une chaîne immuable dans Obrain.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use obrain_common::types::{NodeId, PropertyKey, Value};
use obrain_core::graph::traits::{GraphStore, GraphStoreMut};
use obrain_substrate::SubstrateStore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use this_harness::{
    ConversationIdentity, ConversationMessageSource, MemoryAssertion, MemoryExchange,
};

use crate::memoire_conversation::{check_memory_write, exchange_at, lock_memory, memory_substrate};
use crate::storage::ObrainStore;

/// Label réservé aux versions d'affirmations de la mémoire.
pub const ASSERTION_LABEL: &str = ":ThisConversationAssertion";
const GROUP: &str = "_conversation_assertion_key";
const ENTITY: &str = "_conversation_assertion_entity";
const SCOPE: &str = "_conversation_assertion_scope";
const DATA: &str = "_conversation_assertion_data";

/// Identité logique d'une affirmation, indépendante des fils qui l'ont exprimée.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AssertionKey {
    pub entity: String,
    pub scope: String,
    pub subject: String,
    pub key: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssertionKind {
    Decision,
    Preference,
    Commitment,
    /// Geste positif attesté par une source humaine. Le rappel automatique
    /// demande en plus une activation synaptique, pas une ressemblance du texte.
    Practice,
}

/// Référence logique de l'échange et de son message utilisateur d'origine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssertionSource {
    pub identity: ConversationIdentity,
    pub input_id: u64,
    pub message: ConversationMessageSource,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assertion {
    pub key: AssertionKey,
    /// Identifiant stable de cette version, fourni par l'hôte pour permettre le rejeu.
    pub version: String,
    pub kind: AssertionKind,
    /// Extrait verbatim du message utilisateur référencé par `source`.
    pub text: String,
    pub source: AssertionSource,
}

impl From<Assertion> for MemoryAssertion {
    fn from(assertion: Assertion) -> Self {
        let kind = match assertion.kind {
            AssertionKind::Decision => "décision",
            AssertionKind::Preference => "préférence",
            AssertionKind::Commitment => "engagement",
            AssertionKind::Practice => "geste confirmé",
        };
        Self {
            kind: kind.to_string(),
            subject: assertion.key.subject,
            key: assertion.key.key,
            version: assertion.version,
            text: assertion.text,
            identity: assertion.source.identity,
            source: assertion.source.message,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssertionStatus {
    Current,
    Superseded,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssertionRevision {
    pub assertion: Assertion,
    pub replaces: Option<String>,
    pub status: AssertionStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct StoredVersion {
    assertion: Assertion,
    replaces: Option<String>,
    /// Position de la version dans la chaîne, en commençant à zéro.
    ordinal: u64,
}

impl StoredVersion {
    fn into_revision(self, status: AssertionStatus) -> AssertionRevision {
        AssertionRevision {
            assertion: self.assertion,
            replaces: self.replaces,
            status,
        }
    }
}

pub struct ObrainAssertionMemory {
    store: Arc<ObrainStore>,
}

impl ObrainAssertionMemory {
    /// Utilise la même base Obrain que le magasin des échanges.
    pub fn new(store: Arc<ObrainStore>) -> Self {
        Self { store }
    }

    /// Inscrit la première version d'une affirmation, ou acquitte son rejeu exact.
    pub fn observe(&self, assertion: &Assertion) -> Result<(), String> {
        self.publish(assertion, None)
    }

    /// Remplace explicitement la version courante. Le rejeu exact reste acquittable.
    pub fn correct(&self, previous_version: &str, replacement: &Assertion) -> Result<(), String> {
        if previous_version.trim().is_empty() || previous_version == replacement.version {
            return Err("affirmation : version précédente invalide".into());
        }
        self.publish(replacement, Some(previous_version))
    }

    /// Lit toutes les versions de la plus ancienne à la plus récente.
    pub fn history(&self, key: &AssertionKey) -> Result<Vec<AssertionRevision>, String> {
        let group = group_key(key)?;
        let _guard = lock_memory()?;
        let substrate = memory_substrate(&self.store)?;
        let versions = stored_history(&substrate, key, &group)?;
        let count = versions.len();
        Ok(versions
            .into_iter()
            .enumerate()
            .map(|(index, version)| {
                let status = if index + 1 == count {
                    AssertionStatus::Current
                } else {
                    AssertionStatus::Superseded
                };
                version.into_revision(status)
            })
            .collect())
    }

    /// Lit la seule version courante de cette affirmation.
    pub fn current(&self, key: &AssertionKey) -> Result<Option<AssertionRevision>, String> {
        Ok(self.history(key)?.pop())
    }

    /// Rend les versions courantes du périmètre, avec leur citation relue et attestée.
    pub fn current_in_scope(
        &self,
        entity: &str,
        scope: &str,
    ) -> Result<Vec<AssertionRevision>, String> {
        self.current_for_conversations(entity, scope, None)
    }

    pub(crate) fn current_for_conversations(
        &self,
        entity: &str,
        scope: &str,
        conversations: Option<&BTreeSet<String>>,
    ) -> Result<Vec<AssertionRevision>, String> {
        if entity.trim().is_empty() || scope.trim().is_empty() {
            return Err("affirmation : entité ou périmètre vide".into());
        }
        let _guard = lock_memory()?;
        let substrate = memory_substrate(&self.store)?;
        let nodes = substrate.find_nodes_by_properties_for_label(
            ASSERTION_LABEL,
            &[(ENTITY, Value::from(entity)), (SCOPE, Value::from(scope))],
        );
        let mut groups: BTreeMap<AssertionKey, Vec<StoredVersion>> = BTreeMap::new();
        for node in nodes {
            let version = read_version(&substrate, node)?;
            let key = &version.assertion.key;
            if key.entity != entity || key.scope != scope {
                return Err("affirmation : périmètre de version incohérent".into());
            }
            groups.entry(key.clone()).or_default().push(version);
        }
        let mut current = Vec::with_capacity(groups.len());
        for (key, mut versions) in groups {
            validate_history(&mut versions, &key)?;
            if let Some(version) = versions.pop() {
                if conversations.is_some_and(|ids| {
                    !ids.contains(&version.assertion.source.identity.conversation)
                }) {
                    continue;
                }
                attest_assertion(&substrate, &version.assertion)?;
                current.push(version.into_revision(AssertionStatus::Current));
            }
        }
        Ok(current)
    }

    /// Relit l'échange source et vérifie à nouveau son attribution.
    pub fn resolve_source(
        &self,
        key: &AssertionKey,
        source: &AssertionSource,
    ) -> Result<MemoryExchange, String> {
        let _guard = lock_memory()?;
        let substrate = memory_substrate(&self.store)?;
        attested_source(&substrate, key, source)
    }

    fn publish(&self, assertion: &Assertion, replaces: Option<&str>) -> Result<(), String> {
        let group = group_key(&assertion.key)?;
        if assertion.version.trim().is_empty() || assertion.text.trim().is_empty() {
            return Err("affirmation : version ou texte vide".into());
        }
        let _guard = lock_memory()?;
        check_memory_write(&self.store)?;
        let substrate = memory_substrate(&self.store)?;
        attest_assertion(&substrate, assertion)?;
        let versions = stored_history(&substrate, &assertion.key, &group)?;
        if let Some(existing) = versions
            .iter()
            .find(|v| v.assertion.version == assertion.version)
        {
            if existing.assertion != *assertion || existing.replaces.as_deref() != replaces {
                return Err("affirmation : rejeu divergent".into());
            }
            return self.store.commit_wal().map_err(|e| e.to_string());
        }

        let current = versions.last();
        if current.map(|v| v.assertion.version.as_str()) != replaces {
            return Err("affirmation : la version à remplacer n'est plus courante".into());
        }
        if current.is_some_and(|v| v.assertion.kind != assertion.kind) {
            return Err("affirmation : la correction change le type de l'affirmation".into());
        }
        let version = StoredVersion {
            assertion: assertion.clone(),
            replaces: replaces.map(str::to_owned),
            ordinal: versions.len() as u64,
        };
        let data = serde_json::to_string(&version).map_err(|e| format!("affirmation : {e}"))?;
        // Une seule unité native : la nouvelle version porte déjà sa preuve et
        // le remplacement. Le statut de la précédente découle de cette publication.
        let id = substrate.create_node_with_props(
            &[ASSERTION_LABEL],
            &[
                (GROUP.into(), Value::from(group)),
                (ENTITY.into(), Value::from(assertion.key.entity.as_str())),
                (SCOPE.into(), Value::from(assertion.key.scope.as_str())),
                (DATA.into(), Value::from(data)),
            ],
        );
        if !id.is_valid() || read_version(&substrate, id)? != version {
            return Err("affirmation : création incomplète".into());
        }
        self.store.commit_wal().map_err(|e| e.to_string())
    }
}

fn attest_assertion(substrate: &SubstrateStore, assertion: &Assertion) -> Result<(), String> {
    let source = attested_source(substrate, &assertion.key, &assertion.source)?;
    if assertion.text.trim().is_empty() || !source.user.contains(assertion.text.as_str()) {
        return Err("affirmation : extrait absent du message source".into());
    }
    Ok(())
}

fn attested_source(
    substrate: &SubstrateStore,
    key: &AssertionKey,
    source: &AssertionSource,
) -> Result<MemoryExchange, String> {
    if source.identity.entity != key.entity || source.identity.scope != key.scope {
        return Err("affirmation : source hors de son périmètre".into());
    }
    if source.message.id.trim().is_empty() || source.message.author.trim().is_empty() {
        return Err("affirmation : identifiant ou auteur de source absent".into());
    }
    let exchange = exchange_at(substrate, &source.identity, source.input_id)?
        .ok_or_else(|| "affirmation : échange source absent".to_string())?;
    if exchange.source.as_ref() != Some(&source.message) {
        return Err("affirmation : le message ou l'auteur ne correspond pas à la source".into());
    }
    Ok(exchange)
}

fn group_key(key: &AssertionKey) -> Result<String, String> {
    if [&key.entity, &key.scope, &key.subject, &key.key]
        .iter()
        .any(|value| value.trim().is_empty())
    {
        return Err("affirmation : identité incomplète".into());
    }
    // Une taille fixe permet une sonde d'égalité indexée même pour les sujets
    // longs. La lecture revérifie aussi l'identité complète de chaque hit.
    let bytes = serde_json::to_vec(key).map_err(|e| format!("identifiant d'affirmation : {e}"))?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

#[cfg(test)]
#[test]
fn empreinte_d_affirmation_compatible_avec_la_cle_persistee() {
    let key = AssertionKey {
        entity: "entite".into(),
        scope: "workspace".into(),
        subject: "sujet".into(),
        key: "cle".into(),
    };
    assert_eq!(
        group_key(&key).unwrap(),
        "365a4b1eae2eb45dbc41fd5e88e1728615804673b691b7992ad9e76adcc3fb27"
    );
}

fn stored_history(
    substrate: &SubstrateStore,
    key: &AssertionKey,
    group: &str,
) -> Result<Vec<StoredVersion>, String> {
    let mut versions: Vec<_> = substrate
        .find_nodes_by_properties_for_label(ASSERTION_LABEL, &[(GROUP, Value::from(group))])
        .into_iter()
        .map(|id| read_version(substrate, id))
        .collect::<Result<_, _>>()?;
    validate_history(&mut versions, key)?;
    Ok(versions)
}

fn validate_history(versions: &mut [StoredVersion], key: &AssertionKey) -> Result<(), String> {
    versions.sort_unstable_by_key(|version| version.ordinal);
    let mut previous = None;
    let mut seen = HashSet::new();
    let kind = versions.first().map(|version| version.assertion.kind);
    for (index, version) in versions.iter().enumerate() {
        if version.assertion.key != *key
            || version.ordinal != index as u64
            || version.replaces.as_deref() != previous
            || Some(version.assertion.kind) != kind
            || !seen.insert(version.assertion.version.as_str())
        {
            return Err("affirmation : chaîne de versions incohérente".into());
        }
        previous = Some(version.assertion.version.as_str());
    }
    Ok(())
}

fn read_version(substrate: &SubstrateStore, id: NodeId) -> Result<StoredVersion, String> {
    let data = substrate
        .get_node_property(id, &PropertyKey::new(DATA))
        .ok_or_else(|| format!("contenu absent pour l'affirmation {id:?}"))?;
    let text = data
        .as_str()
        .ok_or_else(|| format!("contenu invalide pour l'affirmation {id:?}"))?;
    serde_json::from_str(text).map_err(|e| format!("affirmation {id:?} illisible : {e}"))
}
