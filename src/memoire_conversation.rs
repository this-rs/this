//! Mémoire conversationnelle persistée dans le substrat natif d'Obrain.

#[cfg(feature = "obrain-cognitive")]
use std::collections::BTreeMap;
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
    ConversationIdentity, ConversationMemory, Embed, MemoryAssertion, MemoryExchange,
    MemoryMessageRef, MemoryQuery, RevisionOutcome, SpeechAttribution, SpeechAttributionRevision,
    vectoriser, verifier_espace,
};

#[cfg(feature = "obrain-cognitive")]
use this_harness::MemoryFeedback;

#[cfg(feature = "obrain-cognitive")]
use crate::memoire_synaptique::{
    SynapticRecall, record_feedback, spread_feedback_with_candidates_at, unix_seconds,
};
use crate::{
    memoire_assertion::{AssertionKind, ObrainAssertionMemory},
    memoire_locuteur::ObrainSpeechAttributions,
    storage::ObrainStore,
};

#[cfg(feature = "obrain-cognitive")]
use this_harness::conversation_graph::{ConversationGraph, Trace, WINDOW};

/// Incidences privées scellées avec la source, dans le même enregistrement Obrain.
#[cfg(feature = "obrain-cognitive")]
const TRACE: &str = "_conversation_graph_v1";

/// Label réservé aux échanges enregistrés par le port mémoire.
pub const CONVERSATION_EXCHANGE_LABEL: &str = ":ThisConversationExchange";
const KEY: &str = "_conversation_memory_key";
const SOURCE_KEY: &str = "_conversation_message_key";
const ENTITY: &str = "_conversation_memory_entity";
const SCOPE: &str = "_conversation_memory_scope";
const DATA: &str = "_conversation_memory_data";
const RECALL_LIMIT: usize = 8;
#[cfg(feature = "obrain-cognitive")]
const SYNAPTIC_PRIORITY_LIMIT: usize = RECALL_LIMIT / 2;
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

struct StoredExchange {
    #[cfg(feature = "obrain-cognitive")]
    node: NodeId,
    exchange: MemoryExchange,
}

/// Vérifie auprès de l'hôte qu'un échange durable est toujours visible.
/// Le filtre intervient avant le classement, la diffusion et l'écriture d'un retour.
#[async_trait(?Send)]
pub trait ConversationSourceFilter {
    async fn allows(&self, exchange: &MemoryExchange) -> Result<bool, String>;
}

pub struct ObrainConversationMemory {
    store: Arc<ObrainStore>,
    embedding: Option<Rc<dyn Embed>>,
    conversations: Option<BTreeSet<String>>,
    source_filter: Option<Rc<dyn ConversationSourceFilter>>,
    #[cfg(feature = "obrain-cognitive")]
    conversation_graph: bool,
    #[cfg(feature = "obrain-cognitive")]
    synaptic_reflexes: bool,
}

impl ObrainConversationMemory {
    /// Utilise le graphe persistant déjà ouvert par l'hôte.
    pub fn new(store: Arc<ObrainStore>) -> Self {
        Self {
            store,
            embedding: None,
            conversations: None,
            source_filter: None,
            #[cfg(feature = "obrain-cognitive")]
            conversation_graph: false,
            #[cfg(feature = "obrain-cognitive")]
            synaptic_reflexes: false,
        }
    }

    /// Indexe les reprises entre les deux paroles de chaque nouvel échange.
    /// Les voisins complètent les places libres du rappel après filtrage de
    /// l'hôte. Aucun retour synaptique ni aucune assertion n'est produit.
    #[cfg(feature = "obrain-cognitive")]
    pub fn with_conversation_graph(mut self) -> Self {
        self.conversation_graph = true;
        self
    }

    /// En projection active, rappel de versions courantes et de gestes
    /// atteints par des synapses confirmées. Les échanges bruts restent
    /// archivés (et consultables par référence), pas dans le prompt.
    #[cfg(feature = "obrain-cognitive")]
    pub fn with_synaptic_reflexes(mut self) -> Self {
        self.synaptic_reflexes = true;
        self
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

    /// Vérifie les sources du rappel et les deux messages d'un retour synaptique.
    pub fn with_source_filter(mut self, filter: Rc<dyn ConversationSourceFilter>) -> Self {
        self.source_filter = Some(filter);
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

    /// Sources humaines récentes du périmètre fourni par l'hôte. La
    /// confirmation d'un lien utilise leurs références, jamais le texte.
    pub fn recent_for_feedback(
        &self,
        identity: &ConversationIdentity,
        limit: usize,
    ) -> Result<Vec<MemoryExchange>, String> {
        validate_identity(identity)?;
        let mut exchanges = self.scoped_exchanges(identity)?;
        exchanges.retain(|row| row.exchange.source.is_some());
        exchanges.sort_unstable_by(|a, b| chronological(&b.exchange, &a.exchange));
        Ok(exchanges
            .into_iter()
            .take(limit.min(100))
            .map(|row| row.exchange)
            .collect())
    }

    fn conversation_allowed(&self, conversation: &str) -> bool {
        self.conversations
            .as_ref()
            .is_none_or(|conversations| conversations.contains(conversation))
    }

    fn observe_with_order(
        &self,
        exchange: &MemoryExchange,
        #[allow(unused_variables)] next_input_id: Option<u64>,
    ) -> Result<(), String> {
        validate_identity(&exchange.identity)?;
        let key = exchange_key(&exchange.identity, exchange.input_id)?;
        let source_key = exchange
            .source
            .as_ref()
            .map(|source| message_key(&exchange.identity, &source.id))
            .transpose()?;
        let data = serde_json::to_string(exchange).map_err(|e| format!("échange : {e}"))?;
        // Hors verrou, une seule fois à la clôture. Les anciens échanges restent
        // lisibles sans migration et un rejeu ne modifie pas leurs propriétés.
        #[cfg(feature = "obrain-cognitive")]
        let trace = self
            .conversation_graph
            .then(|| match next_input_id {
                Some(next) => Trace::observe_published(exchange, next),
                None => Trace::observe(exchange),
            })
            .flatten()
            .and_then(|trace| trace.encode());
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
                #[cfg(feature = "obrain-cognitive")]
                if let Some(trace) = trace {
                    properties.push((TRACE.into(), Value::from(trace)));
                }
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

    #[cfg(feature = "obrain-cognitive")]
    fn feedback_endpoint(
        &self,
        substrate: &SubstrateStore,
        scope: &ConversationIdentity,
        source: &MemoryMessageRef,
    ) -> Result<StoredExchange, String> {
        if !self.conversation_allowed(&source.conversation) {
            return Err("association : message hors des fils autorisés".into());
        }
        let identity = ConversationIdentity {
            conversation: source.conversation.clone(),
            ..scope.clone()
        };
        let Some(row) = node_for_message(substrate, &identity, &source.id)? else {
            return Err("association : message source absent du périmètre".into());
        };
        Ok(row)
    }

    fn scoped_exchanges(
        &self,
        identity: &ConversationIdentity,
    ) -> Result<Vec<StoredExchange>, String> {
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
            if self.conversation_allowed(&exchange.identity.conversation) {
                exchanges.push(StoredExchange {
                    #[cfg(feature = "obrain-cognitive")]
                    node,
                    exchange,
                });
            }
        }
        Ok(exchanges)
    }

    #[cfg(feature = "obrain-cognitive")]
    fn synaptic_activation(
        &self,
        identity: &ConversationIdentity,
        ranks: &[(f64, StoredExchange)],
        candidates: &BTreeMap<(String, String), NodeId>,
        now: Option<u64>,
    ) -> Result<SynapticRecall, String> {
        // Les graines viennent du rappel de base. La propagation peut faire
        // remonter une parole dont le texte n'a aucun mot commun avec la demande.
        let seeds: Vec<_> = ranks
            .iter()
            .filter(|(score, row)| *score > 0.0 && row.exchange.source.is_some())
            .map(|(score, row)| (row.node, *score))
            .collect();
        if seeds.is_empty() {
            return Ok(SynapticRecall::default());
        }
        let allowed = ranks
            .iter()
            .filter(|(_, row)| row.exchange.source.is_some())
            .map(|(_, row)| row.node)
            .collect();
        let now = match now {
            Some(now) => now,
            None => unix_seconds()?,
        };
        spread_feedback_with_candidates_at(&self.store, identity, &allowed, &seeds, now, candidates)
    }

    /// Un échange direct peut conduire à un autre échange sans terme commun
    /// avec la demande. Le graphe ne supplante ni un résultat direct ni un
    /// jugement explicite, même lorsque ce dernier n'a plus de poids actif.
    #[cfg(feature = "obrain-cognitive")]
    fn complement(
        &self,
        ranks: &[(f64, StoredExchange)],
        seeds: &[NodeId],
        candidates: &BTreeMap<(String, String), NodeId>,
        judged: &BTreeSet<(NodeId, NodeId)>,
    ) -> Result<Vec<NodeId>, String> {
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        let direct = ranks.iter().filter(|(score, _)| *score > 0.0).count();
        let limit = RECALL_LIMIT.saturating_sub(direct).min(2);
        if limit == 0 {
            return Ok(Vec::new());
        }
        let selected: BTreeSet<_> = candidates.values().copied().collect();
        let rows = ranks
            .iter()
            .map(|(_, row)| row)
            .filter(|row| selected.contains(&row.node));
        // La lecture des propriétés seule tient le verrou, jamais la construction
        // du graphe ni le parcours. Une ancienne source sans trace est ignorée.
        let traces: Vec<_> = {
            let _guard = lock_memory()?;
            let substrate = memory_substrate(&self.store)?;
            let prop = PropertyKey::new(TRACE);
            rows.filter_map(|row| Some((row, substrate.get_node_property(row.node, &prop)?)))
                .collect()
        };
        let graph = ConversationGraph::project(traces.into_iter().filter_map(|(row, raw)| {
            let trace = Trace::decode(&row.exchange, raw.as_str()?)?;
            Some((row.node, row.exchange.at_ms, trace))
        }));
        let mut extra = Vec::new();
        for &seed in seeds {
            for neighbor in graph.neighbors(seed) {
                let node = neighbor.key;
                if !extra.contains(&node)
                    && !seeds
                        .iter()
                        .any(|&s| judged.contains(&(s.min(node), s.max(node))))
                    && ranks
                        .iter()
                        .any(|(score, row)| row.node == node && *score == 0.0)
                {
                    extra.push(node);
                    if extra.len() == limit {
                        return Ok(extra);
                    }
                }
            }
        }
        Ok(extra)
    }

    async fn direct_ranks(
        &self,
        query: &MemoryQuery<'_>,
    ) -> Result<Vec<(f64, StoredExchange)>, String> {
        let mut exchanges = self.scoped_exchanges(query.identity)?;
        if let Some(filter) = &self.source_filter {
            // Ne jamais garder le verrou Obrain pendant un appel de l'hôte.
            let mut accessibles = Vec::with_capacity(exchanges.len());
            for row in exchanges {
                if filter.allows(&row.exchange).await? {
                    accessibles.push(row);
                }
            }
            exchanges = accessibles;
        }
        let similarities = match &self.embedding {
            Some(embedding) if !exchanges.is_empty() => {
                exchanges.sort_unstable_by(|a, b| chronological(&b.exchange, &a.exchange));
                semantic_scores(embedding.as_ref(), query.text, &exchanges).await
            }
            _ => Vec::new(),
        };
        let terms = words(query.text);
        let mut ranks: Vec<_> = exchanges
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let exchange = &row.exchange;
                let mut mentioned = words(&exchange.user);
                if let Some(assistant) = &exchange.assistant {
                    mentioned.extend(words(assistant));
                }
                let shared = terms.intersection(&mentioned).count();
                let semantic = similarities.get(index).copied().unwrap_or_default();
                let score = shared as f64 / terms.len().max(1) as f64 + f64::from(semantic);
                (score, row)
            })
            .collect();
        ranks.sort_unstable_by(compare_rank);

        Ok(ranks)
    }

    #[cfg(feature = "obrain-cognitive")]
    async fn activated_practices(
        &self,
        query: &MemoryQuery<'_>,
    ) -> Result<Vec<MemoryAssertion>, String> {
        let ranks = self.direct_ranks(query).await?;
        // Source admission and semantic ranking can await the host. Read
        // current practice versions after both, not before those awaits.
        let practices: Vec<_> = ObrainAssertionMemory::new(Arc::clone(&self.store))
            .current_for_conversations(
                &query.identity.entity,
                &query.identity.scope,
                self.conversations.as_ref(),
            )?
            .into_iter()
            .map(|v| v.assertion)
            .filter(|a| a.kind == AssertionKind::Practice)
            .collect();
        if practices.is_empty() {
            return Ok(Vec::new());
        }
        // Self-similarity is not evidence: a candidate may be reached, never
        // seed its own promotion. Filtered sources can't seed or bridge.
        let key = |conversation: &str, message: &str| (conversation.to_owned(), message.to_owned());
        let admissible: BTreeMap<_, _> = ranks
            .iter()
            .filter_map(|(_, row)| {
                let source = row.exchange.source.as_ref()?;
                Some((
                    key(&row.exchange.identity.conversation, &source.id),
                    row.node,
                ))
            })
            .collect();
        let candidates: BTreeSet<_> = practices
            .iter()
            .filter_map(|a| {
                admissible
                    .get(&key(&a.source.identity.conversation, &a.source.message.id))
                    .copied()
            })
            .collect();
        // Keep all visible nodes for the projection but zero the candidates'
        // direct score. Only propagated, net-positive activation counts.
        let ranks: Vec<_> = ranks
            .into_iter()
            .map(|(score, row)| {
                (
                    if candidates.contains(&row.node) {
                        0.0
                    } else {
                        score
                    },
                    row,
                )
            })
            .collect();
        let hits: BTreeMap<_, _> = self
            .synaptic_activation(query.identity, &ranks, &BTreeMap::new(), None)?
            .neighbors
            .into_iter()
            .collect();
        let mut result: Vec<_> = practices
            .into_iter()
            .filter_map(|a| {
                let node =
                    admissible.get(&key(&a.source.identity.conversation, &a.source.message.id))?;
                let score = *hits.get(node)?;
                // A bounded context slot must not be filled by residual activation.
                (score >= 0.02).then_some((score, a))
            })
            .collect();
        result.sort_by(|(left, a), (right, b)| right.total_cmp(left).then(a.key.cmp(&b.key)));
        Ok(result.into_iter().take(2).map(|(_, a)| a.into()).collect())
    }

    // Le temps explicite rend la projection testable sans port public d'horloge.
    // None conserve l'échantillonnage natif au point de projection, après les
    // appels asynchrones au filtre de l'hôte et au fournisseur d'embeddings.
    pub(crate) async fn recall_with_time(
        &self,
        query: &MemoryQuery<'_>,
        #[cfg(feature = "obrain-cognitive")] now: Option<u64>,
    ) -> Result<Vec<MemoryExchange>, String> {
        validate_identity(query.identity)?;
        if query.text.trim().is_empty() {
            return Ok(Vec::new());
        }

        let mut ranks = self.direct_ranks(query).await?;

        #[cfg(feature = "obrain-cognitive")]
        {
            // Ne pas chaîner les suggestions entre elles ni amorcer le graphe
            // sur un score uniquement issu du retour synaptique.
            let seeds: Vec<_> = ranks
                .iter()
                .take_while(|(score, _)| self.conversation_graph && *score >= 0.25)
                .filter(|(_, row)| row.exchange.source.is_some())
                .take(3)
                .map(|(_, row)| row.node)
                .collect();
            // Le classement contient les résultats directs puis les autres
            // échanges du plus récent au plus ancien. Les droits sont déjà filtrés.
            let mut candidates = BTreeMap::new();
            if !seeds.is_empty()
                && ranks
                    .get(RECALL_LIMIT - 1)
                    .is_none_or(|(score, _)| *score == 0.0)
            {
                candidates.extend(
                    ranks
                        .iter()
                        .filter_map(|(_, row)| {
                            let source = row.exchange.source.as_ref()?;
                            Some((
                                (
                                    row.exchange.identity.conversation.clone(),
                                    source.id.clone(),
                                ),
                                row.node,
                            ))
                        })
                        .take(WINDOW),
                );
            }
            let SynapticRecall {
                anchors,
                neighbors,
                judged,
            } = self.synaptic_activation(query.identity, &ranks, &candidates, now)?;
            if !anchors.is_empty() {
                // Conserve les points de départ et quelques preuves associées
                // même si des rappels directs similaires saturent le classement.
                let priority: BTreeSet<_> = anchors
                    .into_iter()
                    .chain(neighbors.iter().map(|&(node, _)| node))
                    .take(SYNAPTIC_PRIORITY_LIMIT)
                    .collect();
                let activation: BTreeMap<_, _> = neighbors.into_iter().collect();
                for (score, row) in &mut ranks {
                    *score = score.max(activation.get(&row.node).copied().unwrap_or_default());
                }
                ranks.sort_unstable_by(|a, b| {
                    priority
                        .contains(&b.1.node)
                        .cmp(&priority.contains(&a.1.node))
                        .then_with(|| compare_rank(a, b))
                });
            }
            let extra = self.complement(&ranks, &seeds, &candidates, &judged)?;
            ranks.retain(|(score, row)| *score > 0.0 || extra.contains(&row.node));
        }
        #[cfg(not(feature = "obrain-cognitive"))]
        ranks.retain(|(score, _)| *score > 0.0);
        ranks.truncate(RECALL_LIMIT);
        ranks.sort_unstable_by(|(_, a), (_, b)| chronological(&a.exchange, &b.exchange));
        Ok(ranks.into_iter().map(|(_, row)| row.exchange).collect())
    }
}

#[async_trait(?Send)]
impl ConversationMemory for ObrainConversationMemory {
    async fn observe(&self, exchange: &MemoryExchange) -> Result<(), String> {
        self.observe_with_order(exchange, None)
    }

    async fn observe_published(
        &self,
        exchange: &MemoryExchange,
        next_input_id: u64,
    ) -> Result<(), String> {
        self.observe_with_order(exchange, Some(next_input_id))
    }

    #[cfg(feature = "obrain-cognitive")]
    async fn feedback(&self, feedback: &MemoryFeedback) -> Result<(), String> {
        validate_identity(&feedback.identity)?;
        if !self.conversation_allowed(&feedback.identity.conversation) {
            return Err("association : fil de confirmation hors du périmètre".into());
        }
        let sources = |substrate: &SubstrateStore| {
            let first = self.feedback_endpoint(substrate, &feedback.identity, &feedback.first)?;
            let second = self.feedback_endpoint(substrate, &feedback.identity, &feedback.second)?;
            if first.node == second.node {
                return Err("association : deux messages distincts sont nécessaires".into());
            }
            Ok::<_, String>([first, second])
        };
        let attested = if let Some(filter) = &self.source_filter {
            let snapshot = {
                let _guard = lock_memory()?;
                let substrate = memory_substrate(&self.store)?;
                sources(&substrate)?
            };
            for row in &snapshot {
                if !filter.allows(&row.exchange).await? {
                    return Err("association : visibilité du message source non attestée".into());
                }
            }
            Some(snapshot)
        } else {
            None
        };

        // Résoudre à nouveau les références sous le verrou après l'appel de l'hôte.
        let _guard = lock_memory()?;
        check_memory_write(&self.store)?;
        let substrate = memory_substrate(&self.store)?;
        let current = sources(&substrate)?;
        if attested.is_some_and(|old| {
            old.iter()
                .zip(&current)
                .any(|(old, current)| old.exchange != current.exchange)
        }) {
            return Err("association : message source modifié pendant l'attestation".into());
        }
        let [first, second] = current;
        record_feedback(&self.store, feedback, first.node, second.node)
    }

    async fn recall(&self, query: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String> {
        #[cfg(feature = "obrain-cognitive")]
        {
            if self.synaptic_reflexes {
                return Ok(Vec::new());
            }
            self.recall_with_time(query, None).await
        }
        #[cfg(not(feature = "obrain-cognitive"))]
        {
            self.recall_with_time(query).await
        }
    }

    #[cfg(feature = "obrain-cognitive")]
    fn volatile_recall(&self) -> bool {
        self.synaptic_reflexes
    }

    #[cfg(feature = "obrain-cognitive")]
    fn compact_prompt(&self) -> bool {
        self.synaptic_reflexes
    }

    async fn recall_assertions(
        &self,
        query: &MemoryQuery<'_>,
    ) -> Result<Vec<MemoryAssertion>, String> {
        let terms = words(query.text);
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let assertions = ObrainAssertionMemory::new(Arc::clone(&self.store));
        let revisions = assertions.current_for_conversations(
            &query.identity.entity,
            &query.identity.scope,
            self.conversations.as_ref(),
        )?;
        #[cfg(feature = "obrain-cognitive")]
        let has_practices = revisions
            .iter()
            .any(|v| v.assertion.kind == AssertionKind::Practice);
        let mut matches: Vec<_> = revisions
            .into_iter()
            .map(|v| v.assertion)
            .filter(|a| a.kind != AssertionKind::Practice)
            .filter_map(|a| {
                let index = format!("{} {} {}", a.key.subject, a.key.key, a.text);
                let score = words(&index).intersection(&terms).count();
                (score > 0).then_some((score, a))
            })
            .collect();
        matches.sort_by_key(|a| std::cmp::Reverse(a.0));
        let mut allowed = Vec::new();
        for (_, assertion) in matches {
            if let Some(filter) = &self.source_filter {
                let exchange = assertions.resolve_source(&assertion.key, &assertion.source)?;
                if !filter.allows(&exchange).await? {
                    continue;
                }
            }
            allowed.push(assertion.into());
            if allowed.len() == RECALL_LIMIT {
                break;
            }
        }
        #[cfg(feature = "obrain-cognitive")]
        if self.synaptic_reflexes && has_practices {
            // Resolve practice versions as the last asynchronous recall
            // stage, so filtering unrelated assertions cannot stale them.
            let mut active = self.activated_practices(query).await?;
            allowed.truncate(RECALL_LIMIT.saturating_sub(active.len()));
            active.extend(allowed);
            return Ok(active);
        }
        Ok(allowed)
    }

    fn supports_speech_attribution(&self) -> bool {
        true
    }

    async fn attribute_speech(
        &self,
        revision: &SpeechAttributionRevision,
    ) -> Result<RevisionOutcome, String> {
        let refused = |reason: &str| {
            Ok(RevisionOutcome::Refused {
                reason: reason.into(),
            })
        };
        if let Err(reason) = revision.validate() {
            return refused(reason);
        }
        if !self.conversation_allowed(&revision.identity.conversation)
            || !self.conversation_allowed(&revision.message.conversation)
        {
            return refused("attribution : fil hors du périmètre autorisé");
        }
        // L'hôte atteste d'abord que la parole est encore visible ; l'écriture relit
        // l'échange sous le verrou et s'abstient s'il a changé entre-temps.
        let attested = match &self.source_filter {
            Some(filter) => {
                let scope = ConversationIdentity {
                    conversation: revision.message.conversation.clone(),
                    ..revision.identity.clone()
                };
                let exchange = {
                    let _guard = lock_memory()?;
                    let substrate = memory_substrate(&self.store)?;
                    exchange_for_message(&substrate, &scope, &revision.message.id)?
                };
                let Some(exchange) = exchange else {
                    return refused("attribution : parole absente du périmètre");
                };
                if !filter.allows(&exchange).await? {
                    return refused("attribution : visibilité de la parole non attestée");
                }
                Some(exchange)
            }
            None => None,
        };
        ObrainSpeechAttributions::new(Arc::clone(&self.store)).revise(revision, attested.as_ref())
    }

    async fn speech_attributions(
        &self,
        query: &MemoryQuery<'_>,
        messages: &[MemoryMessageRef],
    ) -> Result<Vec<SpeechAttribution>, String> {
        validate_identity(query.identity)?;
        let allowed: Vec<MemoryMessageRef> = messages
            .iter()
            .filter(|message| self.conversation_allowed(&message.conversation))
            .cloned()
            .collect();
        ObrainSpeechAttributions::new(Arc::clone(&self.store)).current(query.identity, &allowed)
    }

    async fn speech_attribution_history(
        &self,
        query: &MemoryQuery<'_>,
        message: &MemoryMessageRef,
    ) -> Result<Vec<SpeechAttribution>, String> {
        validate_identity(query.identity)?;
        if !self.conversation_allowed(&message.conversation) {
            return Ok(Vec::new());
        }
        ObrainSpeechAttributions::new(Arc::clone(&self.store)).history(query.identity, message)
    }
}

pub(crate) fn memory_substrate(store: &ObrainStore) -> Result<Arc<SubstrateStore>, String> {
    if store.space().is_some() {
        return Err("mémoire conversationnelle : le graphe par défaut est requis".into());
    }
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
    // ACCESS sérialise les vérifications suivies d'une publication dans ce processus.
    if store
        .db()
        .substrate_handle()
        .is_some_and(|substrate| substrate.avec_substrate(|file| file.est_ecriture_partagee()))
    {
        return Err("mémoire conversationnelle : graphe ouvert en écriture partagée".into());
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
    Ok(node_for_message(substrate, identity, id)?.map(|row| row.exchange))
}

#[cfg(feature = "obrain-cognitive")]
pub(crate) fn node_id_for_message(
    substrate: &SubstrateStore,
    identity: &ConversationIdentity,
    id: &str,
) -> Result<Option<NodeId>, String> {
    Ok(node_for_message(substrate, identity, id)?.map(|row| row.node))
}

fn node_for_message(
    substrate: &SubstrateStore,
    identity: &ConversationIdentity,
    id: &str,
) -> Result<Option<StoredExchange>, String> {
    let row = exchange_row_by_key(substrate, SOURCE_KEY, &message_key(identity, id)?)?;
    if row.as_ref().is_some_and(|row| {
        let stored = &row.exchange;
        stored.identity.entity != identity.entity
            || stored.identity.scope != identity.scope
            || stored.identity.conversation != identity.conversation
            || !stored.source.as_ref().is_some_and(|source| source.id == id)
    }) {
        return Err("mémoire conversationnelle : identité de message incohérente".into());
    }
    Ok(row)
}

pub(crate) fn message_key(identity: &ConversationIdentity, id: &str) -> Result<String, String> {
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
    Ok(hex::encode(Sha256::digest(bytes)))
}

#[cfg(test)]
#[test]
fn empreinte_de_message_compatible_avec_la_cle_persistee() {
    let identity = ConversationIdentity {
        entity: "entite".into(),
        scope: "workspace".into(),
        conversation: "conversation".into(),
        session: "session".into(),
    };
    assert_eq!(
        message_key(&identity, "message").unwrap(),
        "93b9b6f5d67fceddb4ad5df9e22e4867f32b24514716c1e174922ab807ae29e2"
    );
}

fn exchange_by_key(
    substrate: &SubstrateStore,
    property: &str,
    key: &str,
) -> Result<Option<MemoryExchange>, String> {
    Ok(exchange_row_by_key(substrate, property, key)?.map(|row| row.exchange))
}

fn exchange_row_by_key(
    substrate: &SubstrateStore,
    property: &str,
    key: &str,
) -> Result<Option<StoredExchange>, String> {
    let nodes = substrate.find_nodes_by_properties_for_label(
        CONVERSATION_EXCHANGE_LABEL,
        &[(property, Value::from(key))],
    );
    match nodes.as_slice() {
        [] => Ok(None),
        [id] => Ok(Some(StoredExchange {
            #[cfg(feature = "obrain-cognitive")]
            node: *id,
            exchange: read_exchange(substrate, *id)?,
        })),
        _ => Err("mémoire conversationnelle : identifiant d'échange ambigu".into()),
    }
}

async fn semantic_scores(embed: &dyn Embed, query: &str, exchanges: &[StoredExchange]) -> Vec<f32> {
    let Some(space) = embed.modele().cloned() else {
        return Vec::new();
    };
    // Un même lot et une même estampille pour la demande et tous les candidats.
    let mut texts = vec![query.chars().take(EMBED_TEXT_LIMIT).collect()];
    texts.extend(exchanges.iter().take(SEMANTIC_LIMIT).map(|row| {
        let exchange = &row.exchange;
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

fn compare_rank(a: &(f64, StoredExchange), b: &(f64, StoredExchange)) -> std::cmp::Ordering {
    b.0.total_cmp(&a.0)
        .then_with(|| chronological(&b.1.exchange, &a.1.exchange))
}
