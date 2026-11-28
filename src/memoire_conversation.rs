//! Mémoire conversationnelle persistée dans le substrat natif d'Obrain.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use obrain_common::types::{NodeId, PropertyKey, Value};
use obrain_core::graph::traits::{GraphStore, GraphStoreMut};
use obrain_substrate::SubstrateStore;
use this_harness::cognition::cosinus;
use this_harness::{
    ConversationIdentity, ConversationMemory, Embed, MemoryExchange, MemoryQuery, vectoriser,
    verifier_espace,
};

use crate::storage::ObrainStore;

const LABEL: &str = ":ThisConversationExchange";
const KEY: &str = "_conversation_memory_key";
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

pub struct ObrainConversationMemory {
    store: Arc<ObrainStore>,
    embedding: Option<Rc<dyn Embed>>,
}

impl ObrainConversationMemory {
    /// Utilise le graphe persistant déjà ouvert par l'hôte.
    pub fn new(store: Arc<ObrainStore>) -> Self {
        Self {
            store,
            embedding: None,
        }
    }

    /// Ajoute un classement sémantique des échanges récents du périmètre autorisé.
    pub fn with_embedding(mut self, embedding: Rc<dyn Embed>) -> Self {
        self.embedding = Some(embedding);
        self
    }

    fn substrate(&self) -> Result<Arc<SubstrateStore>, String> {
        self.store
            .db()
            .substrate_handle()
            .ok_or_else(|| "mémoire conversationnelle : substrat Obrain indisponible".into())
    }

    fn scoped_exchanges(
        &self,
        identity: &ConversationIdentity,
    ) -> Result<Vec<MemoryExchange>, String> {
        let _guard = ACCESS
            .lock()
            .map_err(|_| "mémoire conversationnelle : accès interrompu".to_string())?;
        let substrate = self.substrate()?;
        let nodes = substrate.find_nodes_by_properties_for_label(
            LABEL,
            &[
                (ENTITY, Value::from(identity.entity.as_str())),
                (SCOPE, Value::from(identity.scope.as_str())),
            ],
        );
        nodes
            .into_iter()
            .map(|node| {
                let exchange = read_exchange(substrate.as_ref(), node)?;
                if exchange.identity.entity != identity.entity
                    || exchange.identity.scope != identity.scope
                {
                    return Err("mémoire conversationnelle : périmètre d'échange incohérent".into());
                }
                Ok(exchange)
            })
            .collect()
    }
}

#[async_trait(?Send)]
impl ConversationMemory for ObrainConversationMemory {
    async fn observe(&self, exchange: &MemoryExchange) -> Result<(), String> {
        validate_identity(&exchange.identity)?;
        let key = serde_json::to_string(&(&exchange.identity, exchange.input_id))
            .map_err(|e| format!("identifiant d'échange : {e}"))?;
        let data = serde_json::to_string(exchange).map_err(|e| format!("échange : {e}"))?;
        let _guard = ACCESS
            .lock()
            .map_err(|_| "mémoire conversationnelle : accès interrompu".to_string())?;
        self.store.check_write().map_err(|e| e.to_string())?;
        if self.store.db().is_read_only() {
            return Err("mémoire conversationnelle : graphe ouvert en lecture seule".into());
        }
        let substrate = self.substrate()?;
        let nodes = substrate
            .find_nodes_by_properties_for_label(LABEL, &[(KEY, Value::from(key.as_str()))]);
        match nodes.as_slice() {
            [] => {
                // Le substrat scelle le nœud et toutes ses propriétés dans une même
                // unité de rejeu. Relire l'échange décèle une création incomplète.
                let id = substrate.create_node_with_props(
                    &[LABEL],
                    &[
                        (KEY.into(), Value::from(key.as_str())),
                        (
                            ENTITY.into(),
                            Value::from(exchange.identity.entity.as_str()),
                        ),
                        (SCOPE.into(), Value::from(exchange.identity.scope.as_str())),
                        (DATA.into(), Value::from(data.as_str())),
                    ],
                );
                if !id.is_valid() || read_exchange(substrate.as_ref(), id)? != *exchange {
                    return Err("mémoire conversationnelle : création incomplète".into());
                }
            }
            [id] if read_exchange(substrate.as_ref(), *id)? == *exchange => {}
            [_] => return Err("mémoire conversationnelle : rejeu divergent".into()),
            _ => return Err("mémoire conversationnelle : identifiant d'échange ambigu".into()),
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
