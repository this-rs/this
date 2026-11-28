//! Mémoire conversationnelle persistée dans le substrat natif d'Obrain.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use obrain_common::types::{NodeId, PropertyKey, Value};
use obrain_core::graph::traits::{GraphStore, GraphStoreMut};
use obrain_substrate::SubstrateStore;
use sha2::{Digest, Sha256};
use this_harness::cognition::cosinus;
use this_harness::{
    ConversationIdentity, ConversationMemory, Embed, MemoryAssertion, MemoryExchange, MemoryQuery,
    vectoriser, verifier_espace,
};

use crate::{memoire_assertion::ObrainAssertionMemory, storage::ObrainStore};

/// Label réservé aux échanges enregistrés par le port mémoire.
pub const CONVERSATION_EXCHANGE_LABEL: &str = ":ThisConversationExchange";
const KEY: &str = "_conversation_memory_key";
const SOURCE_KEY: &str = "_conversation_message_key";
const ENTITY: &str = "_conversation_memory_entity";
const SCOPE: &str = "_conversation_memory_scope";
const DATA: &str = "_conversation_memory_data";
const RECALL_LIMIT: usize = 8;
const SEMANTIC_LIMIT: usize = 32;
const SEMANTIC_MIN: f32 = 0.70;
const EMBED_TEXT_LIMIT: usize = 4_000;

// Le graphe local est ouvert en écriture exclusive. Sérialiser les observations du
// processus couvre aussi les adaptateurs distincts construits sur la même base.
static ACCESS: Mutex<()> = Mutex::new(());

pub(crate) fn lock_memory() -> Result<MutexGuard<'static, ()>, String> {
    ACCESS
        .lock()
        .map_err(|_| "mémoire conversationnelle : accès interrompu".to_string())
}

pub struct ObrainConversationMemory {
    store: Arc<ObrainStore>,
    embedding: Option<Rc<dyn Embed>>,
    conversations: Option<BTreeSet<String>>,
}

impl ObrainConversationMemory {
    /// Utilise le graphe persistant déjà ouvert par l'hôte.
    pub fn new(store: Arc<ObrainStore>) -> Self {
        Self {
            store,
            embedding: None,
            conversations: None,
        }
    }

    /// Ajoute un classement sémantique des échanges récents du périmètre autorisé.
    pub fn with_embedding(mut self, embedding: Rc<dyn Embed>) -> Self {
        self.embedding = Some(embedding);
        self
    }

    /// Borne le rappel aux fils que l'hôte autorise actuellement.
    pub fn with_conversations(mut self, conversations: BTreeSet<String>) -> Self {
        self.conversations = Some(conversations);
        self
    }

    /// Retrouve l'échange durable d'un message, indépendamment du numéro de
    /// file et de la session qui l'ont observé.
    pub fn source_exchange(
        &self,
        identity: &ConversationIdentity,
        message_id: &str,
    ) -> Result<Option<MemoryExchange>, String> {
        validate_identity(identity)?;
        let _guard = lock_memory()?;
        let substrate = memory_substrate(&self.store)?;
        exchange_for_message(&substrate, identity, message_id)
    }

    fn scoped_exchanges(
        &self,
        identity: &ConversationIdentity,
    ) -> Result<Vec<MemoryExchange>, String> {
        let _guard = lock_memory()?;
        let substrate = memory_substrate(&self.store)?;
        let nodes = substrate.find_nodes_by_properties_for_label(
            CONVERSATION_EXCHANGE_LABEL,
            &[
                (ENTITY, Value::from(identity.entity.as_str())),
                (SCOPE, Value::from(identity.scope.as_str())),
            ],
        );
        let mut exchanges = Vec::new();
        for node in nodes {
            let exchange = read_exchange(substrate.as_ref(), node)?;
            if exchange.identity.entity != identity.entity
                || exchange.identity.scope != identity.scope
            {
                return Err("mémoire conversationnelle : périmètre d'échange incohérent".into());
            }
            if self
                .conversations
                .as_ref()
                .is_none_or(|conversations| conversations.contains(&exchange.identity.conversation))
            {
                exchanges.push(exchange);
            }
        }
        Ok(exchanges)
    }
}

#[async_trait(?Send)]
impl ConversationMemory for ObrainConversationMemory {
    async fn observe(&self, exchange: &MemoryExchange) -> Result<(), String> {
        validate_identity(&exchange.identity)?;
        let key = exchange_key(&exchange.identity, exchange.input_id)?;
        let source_key = exchange
            .source
            .as_ref()
            .map(|source| message_key(&exchange.identity, &source.id))
            .transpose()?;
        let data = serde_json::to_string(exchange).map_err(|e| format!("échange : {e}"))?;
        let _guard = lock_memory()?;
        check_memory_write(&self.store)?;
        let substrate = memory_substrate(&self.store)?;
        let precedent = exchange_by_key(&substrate, KEY, &key)?;
        let deja_vu = match source_key.as_deref() {
            Some(source) => exchange_by_key(&substrate, SOURCE_KEY, source)?,
            None => None,
        };
        if let Some(recorded) = deja_vu {
            if precedent.as_ref().is_some_and(|p| p != &recorded)
                || recorded.identity.entity != exchange.identity.entity
                || recorded.identity.scope != exchange.identity.scope
                || recorded.identity.conversation != exchange.identity.conversation
                || recorded.source != exchange.source
                || recorded.user != exchange.user
                || recorded.assistant != exchange.assistant
                || recorded.stop != exchange.stop
            {
                return Err("mémoire conversationnelle : rejeu divergent du message".into());
            }
            return self.store.commit_wal().map_err(|e| e.to_string());
        }
        match precedent {
            None => {
                // Le substrat scelle le nœud et toutes ses propriétés dans une même
                // unité de rejeu. Relire l'échange décèle une création incomplète.
                let mut properties = vec![
                    (KEY.into(), Value::from(key.as_str())),
                    (
                        ENTITY.into(),
                        Value::from(exchange.identity.entity.as_str()),
                    ),
                    (SCOPE.into(), Value::from(exchange.identity.scope.as_str())),
                    (DATA.into(), Value::from(data.as_str())),
                ];
                if let Some(source) = source_key {
                    properties.push((SOURCE_KEY.into(), Value::from(source)));
                }
                let id =
                    substrate.create_node_with_props(&[CONVERSATION_EXCHANGE_LABEL], &properties);
                if !id.is_valid() || read_exchange(substrate.as_ref(), id)? != *exchange {
                    return Err("mémoire conversationnelle : création incomplète".into());
                }
            }
            Some(recorded) if recorded == *exchange => {}
            Some(_) => return Err("mémoire conversationnelle : rejeu divergent".into()),
        }
        // Un rejeu après une erreur de synchronisation doit aussi acquitter la
        // persistance du contenu, y compris les propriétés hors du WAL.
        self.store.commit_wal().map_err(|e| e.to_string())
    }

    async fn recall(&self, query: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String> {
        validate_identity(query.identity)?;
        if query.text.trim().is_empty() {
            return Ok(Vec::new());
        }

        let mut exchanges = self.scoped_exchanges(query.identity)?;
        let similarities = match &self.embedding {
            Some(embedding) if !exchanges.is_empty() => {
                exchanges.sort_unstable_by(|a, b| chronological(b, a));
                semantic_scores(embedding.as_ref(), query.text, &exchanges).await
            }
            _ => Vec::new(),
        };
        let terms = words(query.text);
        let mut matches: Vec<_> = exchanges
            .into_iter()
            .enumerate()
            .filter_map(|(index, exchange)| {
                let mut mentioned = words(&exchange.user);
                if let Some(assistant) = &exchange.assistant {
                    mentioned.extend(words(assistant));
                }
                let shared = terms.intersection(&mentioned).count();
                let semantic = similarities.get(index).copied().unwrap_or_default();
                let score = shared as f32 / terms.len().max(1) as f32 + semantic;
                (score > 0.0).then_some((score, exchange))
            })
            .collect();
        matches.sort_unstable_by(|(a_score, a), (b_score, b)| {
            b_score.total_cmp(a_score).then_with(|| chronological(b, a))
        });
        matches.truncate(RECALL_LIMIT);
        matches.sort_unstable_by(|(_, a), (_, b)| chronological(a, b));
        Ok(matches.into_iter().map(|(_, exchange)| exchange).collect())
    }

    async fn recall_assertions(
        &self,
        query: &MemoryQuery<'_>,
    ) -> Result<Vec<MemoryAssertion>, String> {
        let terms = words(query.text);
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let revisions = ObrainAssertionMemory::new(Arc::clone(&self.store))
            .current_for_conversations(
                &query.identity.entity,
                &query.identity.scope,
                self.conversations.as_ref(),
            )?;
        let mut matches: Vec<_> = revisions
            .into_iter()
            .filter_map(|version| {
                let a = version.assertion;
                let index = format!("{} {} {}", a.key.subject, a.key.key, a.text);
                let score = words(&index).intersection(&terms).count();
                (score > 0).then_some((score, a))
            })
            .collect();
        matches.sort_by(|a, b| b.0.cmp(&a.0));
        Ok(matches
            .into_iter()
            .take(RECALL_LIMIT)
            .map(|(_, assertion)| assertion.into())
            .collect())
    }
}

pub(crate) fn memory_substrate(store: &ObrainStore) -> Result<Arc<SubstrateStore>, String> {
    store
        .db()
        .substrate_handle()
        .ok_or_else(|| "mémoire conversationnelle : substrat Obrain indisponible".into())
}

pub(crate) fn check_memory_write(store: &ObrainStore) -> Result<(), String> {
    store.check_write().map_err(|e| e.to_string())?;
    if store.db().is_read_only() {
        return Err("mémoire conversationnelle : graphe ouvert en lecture seule".into());
    }
    Ok(())
}

pub(crate) fn exchange_at(
    substrate: &SubstrateStore,
    identity: &ConversationIdentity,
    input_id: u64,
) -> Result<Option<MemoryExchange>, String> {
    let exchange = exchange_by_key(substrate, KEY, &exchange_key(identity, input_id)?)?;
    if exchange
        .as_ref()
        .is_some_and(|recorded| recorded.identity != *identity || recorded.input_id != input_id)
    {
        return Err("mémoire conversationnelle : identité d'échange incohérente".into());
    }
    Ok(exchange)
}

fn exchange_key(identity: &ConversationIdentity, input_id: u64) -> Result<String, String> {
    serde_json::to_string(&(identity, input_id)).map_err(|e| format!("identifiant d'échange : {e}"))
}

pub(crate) fn exchange_for_message(
    substrate: &SubstrateStore,
    identity: &ConversationIdentity,
    id: &str,
) -> Result<Option<MemoryExchange>, String> {
    let exchange = exchange_by_key(substrate, SOURCE_KEY, &message_key(identity, id)?)?;
    if exchange.as_ref().is_some_and(|stored| {
        stored.identity.entity != identity.entity
            || stored.identity.scope != identity.scope
            || stored.identity.conversation != identity.conversation
            || !stored.source.as_ref().is_some_and(|source| source.id == id)
    }) {
        return Err("mémoire conversationnelle : identité de message incohérente".into());
    }
    Ok(exchange)
}

fn message_key(identity: &ConversationIdentity, id: &str) -> Result<String, String> {
    if id.trim().is_empty() {
        return Err("mémoire conversationnelle : identifiant du message vide".into());
    }
    let bytes = serde_json::to_vec(&(
        &identity.entity,
        &identity.scope,
        &identity.conversation,
        id,
    ))
    .map_err(|e| format!("identifiant du message : {e}"))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn exchange_by_key(
    substrate: &SubstrateStore,
    property: &str,
    key: &str,
) -> Result<Option<MemoryExchange>, String> {
    let nodes = substrate.find_nodes_by_properties_for_label(
        CONVERSATION_EXCHANGE_LABEL,
        &[(property, Value::from(key))],
    );
    match nodes.as_slice() {
        [] => Ok(None),
        [id] => read_exchange(substrate, *id).map(Some),
        _ => Err("mémoire conversationnelle : identifiant d'échange ambigu".into()),
    }
}

async fn semantic_scores(embed: &dyn Embed, query: &str, exchanges: &[MemoryExchange]) -> Vec<f32> {
    let Some(space) = embed.modele().cloned() else {
        return Vec::new();
    };
    // Un même lot et une même estampille pour la demande et tous les candidats.
    let mut texts = vec![query.chars().take(EMBED_TEXT_LIMIT).collect()];
    texts.extend(exchanges.iter().take(SEMANTIC_LIMIT).map(|exchange| {
        exchange
            .user
            .chars()
            .chain(std::iter::once('\n'))
            .chain(exchange.assistant.as_deref().unwrap_or_default().chars())
            .take(EMBED_TEXT_LIMIT)
            .collect()
    }));
    let Ok(vectors) = vectoriser(embed, &texts).await else {
        return Vec::new();
    };
    if vectors.len() != texts.len()
        || !embed
            .modele()
            .is_some_and(|current| verifier_espace(&space, current).is_ok())
    {
        return Vec::new();
    }
    vectors[1..]
        .iter()
        .map(|vector| {
            cosinus(&vectors[0], vector)
                .filter(|score| *score >= SEMANTIC_MIN)
                .unwrap_or_default()
        })
        .collect()
}

fn read_exchange(substrate: &SubstrateStore, id: NodeId) -> Result<MemoryExchange, String> {
    // La lecture unifiée couvre aussi les chaînes longues, rangées par Obrain
    // dans sa colonne blob dès qu'elles dépassent la taille scalaire.
    let value = substrate
        .get_node_property(id, &PropertyKey::new(DATA))
        .ok_or_else(|| format!("contenu absent pour l'échange {id:?}"))?;
    let data = value
        .as_str()
        .ok_or_else(|| format!("contenu invalide pour l'échange {id:?}"))?;
    serde_json::from_str(data).map_err(|e| format!("contenu illisible pour l'échange {id:?} : {e}"))
}

fn validate_identity(identity: &ConversationIdentity) -> Result<(), String> {
    if [
        &identity.entity,
        &identity.scope,
        &identity.conversation,
        &identity.session,
    ]
    .iter()
    .any(|value| value.trim().is_empty())
    {
        return Err("mémoire conversationnelle : identité incomplète".into());
    }
    Ok(())
}

fn words(text: &str) -> BTreeSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 3)
        .map(str::to_owned)
        .collect()
}

fn chronological(a: &MemoryExchange, b: &MemoryExchange) -> std::cmp::Ordering {
    a.at_ms
        .cmp(&b.at_ms)
        .then_with(|| a.identity.conversation.cmp(&b.identity.conversation))
        .then_with(|| a.identity.session.cmp(&b.identity.session))
        .then_with(|| a.input_id.cmp(&b.input_id))
}
