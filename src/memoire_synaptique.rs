//! Retours explicites persistés et projection synaptique en lecture seule.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use obrain_cognitive::activation::{ActivationSource, SpreadConfig, spread};
use obrain_cognitive::synapse::Synapse;
use obrain_common::types::{NodeId, PropertyKey, Value};
use obrain_core::graph::traits::{GraphStore, GraphStoreMut};
use obrain_substrate::SubstrateStore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use this_harness::{ConversationIdentity, MemoryFeedback, MemoryFeedbackKind, MemoryMessageRef};

use crate::memoire_conversation::{lock_memory, memory_substrate, node_id_for_message};
use crate::storage::ObrainStore;

/// Label réservé au journal natif des associations validées par la personne.
pub const ASSOCIATION_LABEL: &str = ":ThisConversationAssociation";
const KEY: &str = "_conversation_association_event";
const ENTITY: &str = "_conversation_association_entity";
const SCOPE: &str = "_conversation_association_scope";
const DATA: &str = "_conversation_association_data";

const SIGNAL: f64 = 0.5;
const HALF_LIFE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const HISTORY: Duration = Duration::from_secs(4 * HALF_LIFE.as_secs());
const MAX_EVENTS: usize = 2_048;
const MAX_SEEDS: usize = 3;
const MAX_NEIGHBORS: usize = 8;
const MAX_ACTIVATION: usize = 32;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FeedbackEvent {
    at: u64,
    feedback: MemoryFeedback,
}

/// Sous le verrou de la mémoire, après attestation des deux messages et du droit d'écrire.
pub(crate) fn record_feedback(
    store: &ObrainStore,
    feedback: &MemoryFeedback,
    first: NodeId,
    second: NodeId,
) -> Result<(), String> {
    record_feedback_with_time(store, feedback, first, second, None)
}

// Le rejeu garde l'instant d'origine sans même relire l'horloge. None
// échantillonne le temps natif à l'inscription d'un nouvel événement seulement.
fn record_feedback_with_time(
    store: &ObrainStore,
    feedback: &MemoryFeedback,
    first: NodeId,
    second: NodeId,
    now: Option<u64>,
) -> Result<(), String> {
    if !first.is_valid()
        || !second.is_valid()
        || first == second
        || feedback.first == feedback.second
    {
        return Err("association : deux messages distincts sont requis".into());
    }
    if [
        &feedback.id,
        &feedback.identity.entity,
        &feedback.identity.scope,
        &feedback.first.id,
        &feedback.first.conversation,
        &feedback.second.id,
        &feedback.second.conversation,
    ]
    .iter()
    .any(|part| part.trim().is_empty())
    {
        return Err("association : identité incomplète".into());
    }

    let mut feedback = feedback.clone();
    if message_key(&feedback.first) > message_key(&feedback.second) {
        std::mem::swap(&mut feedback.first, &mut feedback.second);
    }
    let key_bytes = serde_json::to_vec(&(
        &feedback.identity.entity,
        &feedback.identity.scope,
        &feedback.id,
    ))
    .map_err(|e| format!("identifiant d'association : {e}"))?;
    let key = hex::encode(Sha256::digest(key_bytes));
    let substrate = memory_substrate(store)?;
    let matches = substrate
        .find_nodes_by_properties_for_label(ASSOCIATION_LABEL, &[(KEY, Value::from(key.as_str()))]);
    match matches.as_slice() {
        [node] => {
            let mut recorded = read_event(&substrate, *node)?.feedback;
            // Le fil de confirmation reste la même origine après réouverture.
            recorded
                .identity
                .session
                .clone_from(&feedback.identity.session);
            if recorded != feedback {
                return Err("association : rejeu divergent".into());
            }
        }
        [] => {
            let now = match now {
                Some(now) => now,
                None => unix_seconds()?,
            };
            let event = FeedbackEvent { at: now, feedback };
            let identity = &event.feedback.identity;
            let data = serde_json::to_string(&event).map_err(|e| format!("association : {e}"))?;
            let properties = [
                (KEY.into(), Value::from(key)),
                (ENTITY.into(), Value::from(identity.entity.as_str())),
                (SCOPE.into(), Value::from(identity.scope.as_str())),
                (DATA.into(), Value::from(data)),
            ];
            let node = substrate.create_node_with_props(&[ASSOCIATION_LABEL], &properties);
            if !node.is_valid()
                || properties.iter().any(|(property, expected)| {
                    substrate.get_node_property(node, property).as_ref() != Some(expected)
                })
            {
                return Err("association : inscription incomplète".into());
            }
        }
        _ => return Err("association : identifiant ambigu".into()),
    }
    // Aucun second registre de poids à acquitter : le journal est l'autorité restaurable.
    store.commit_wal().map_err(|e| e.to_string())
}

#[derive(Default)]
pub(crate) struct SynapticRecall {
    pub anchors: Vec<NodeId>,
    pub neighbors: Vec<(NodeId, f64)>,
    /// Paires candidates déjà jugées, dans l'ordre (min, max). Même un lien
    /// sans poids actif reste du ressort des gestes de la personne.
    pub(crate) judged: BTreeSet<(NodeId, NodeId)>,
}

/// Projection fraîche, sans écriture ; les graines suivent le classement direct.
pub(crate) fn spread_feedback_with_candidates_at(
    store: &ObrainStore,
    identity: &ConversationIdentity,
    allowed: &BTreeSet<NodeId>,
    seeds: &[(NodeId, f64)],
    now: u64,
    candidates: &BTreeMap<(String, String), NodeId>,
) -> Result<SynapticRecall, String> {
    if seeds.is_empty() {
        return Ok(SynapticRecall::default());
    }
    let graph = scoped_projection(store, identity, allowed, now, candidates)?;
    // Les questions nouvellement mémorisées peuvent avoir un bon score lexical.
    // Seules les paroles reliées dans le périmètre peuvent amorcer la diffusion.
    let mut seeded = BTreeSet::new();
    let seeds: Vec<_> = seeds
        .iter()
        .copied()
        .filter(|(node, strength)| {
            strength.is_finite()
                && *strength > 0.0
                && graph.adjacency.contains_key(node)
                && seeded.insert(*node)
        })
        .take(MAX_SEEDS)
        .map(|(node, strength)| (node, strength.min(1.0)))
        .collect();
    if seeds.is_empty() {
        return Ok(SynapticRecall {
            judged: graph.judged,
            ..SynapticRecall::default()
        });
    }
    let config = SpreadConfig::default()
        .with_max_hops(2)
        .with_max_activated_nodes(MAX_ACTIVATION);
    let mut results: Vec<_> = spread(&seeds, &graph, &config)
        .into_iter()
        .filter(|(node, _)| !seeded.contains(node))
        .collect();
    results.sort_unstable_by(descending_strength);
    results.truncate(MAX_ACTIVATION);
    Ok(SynapticRecall {
        anchors: seeds.into_iter().map(|(node, _)| node).collect(),
        neighbors: results,
        judged: graph.judged,
    })
}

fn scoped_projection(
    store: &ObrainStore,
    identity: &ConversationIdentity,
    allowed: &BTreeSet<NodeId>,
    now: u64,
    candidates: &BTreeMap<(String, String), NodeId>,
) -> Result<ScopedSynapses, String> {
    let guard = lock_memory()?;
    let substrate = memory_substrate(store)?;
    let rows = substrate.find_nodes_by_properties_for_label(
        ASSOCIATION_LABEL,
        &[
            (ENTITY, Value::from(identity.entity.as_str())),
            (SCOPE, Value::from(identity.scope.as_str())),
        ],
    );
    let oldest = now.saturating_sub(HISTORY.as_secs());
    let mut endpoints = BTreeMap::new();
    let mut events = BTreeMap::new();
    let mut judged = BTreeSet::new();
    for row in rows {
        let event = read_event(&substrate, row)?;
        let feedback = event.feedback;
        if feedback.identity.entity != identity.entity || feedback.identity.scope != identity.scope
        {
            return Err("association : périmètre incohérent".into());
        }
        let first = (feedback.first.conversation, feedback.first.id);
        let second = (feedback.second.conversation, feedback.second.id);
        // La fenêtre candidate est bornée et attestée par l'hôte. Un rejet
        // y reste opposable même après expiration du poids, sans résoudre
        // les anciennes références dans le substrat ni les mettre en cache.
        if !candidates.is_empty()
            && let (Some(&a), Some(&b)) = (candidates.get(&first), candidates.get(&second))
            && a != b
            && allowed.contains(&a)
            && allowed.contains(&b)
        {
            judged.insert((a.min(b), a.max(b)));
        }
        if event.at < oldest {
            continue;
        }
        let first = allowed_endpoint(&substrate, identity, first, allowed, &mut endpoints)?;
        let second = allowed_endpoint(&substrate, identity, second, allowed, &mut endpoints)?;
        let (Some(first), Some(second)) = (first, second) else {
            continue;
        };
        if first == second {
            return Err("association : les deux sources désignent le même message".into());
        }
        let pair = (first.min(second), first.max(second));
        events.insert((event.at, row), (feedback.id, pair, feedback.kind));
        if events.len() > MAX_EVENTS {
            events.pop_first();
        }
    }
    drop(guard);

    let origin = Instant::now();
    let query_at = origin + Duration::from_secs(now - oldest);
    let mut synapses = BTreeMap::<(NodeId, NodeId), Synapse>::new();
    let mut seen = BTreeSet::new();
    for ((at, _), (id, (first, second), kind)) in events {
        if !seen.insert(id) {
            return Err("association : identifiant ambigu dans la projection".into());
        }
        let recorded_at = origin + Duration::from_secs(at.min(now) - oldest);
        let synapse = synapses
            .entry((first, second))
            .or_insert_with(|| Synapse::new_at(first, second, 0.0, HALF_LIFE, recorded_at));
        let amount = match kind {
            MemoryFeedbackKind::Useful => SIGNAL,
            MemoryFeedbackKind::Rejected => -SIGNAL,
        };
        synapse.reinforce_at(amount, recorded_at);
        synapse.clamp_weight(1.0);
    }
    let weights = synapses
        .into_iter()
        .map(|(pair, synapse)| (pair, synapse.weight_at(query_at)));
    Ok(ScopedSynapses::from_weights(weights, judged))
}

fn allowed_endpoint(
    substrate: &SubstrateStore,
    identity: &ConversationIdentity,
    key: (String, String),
    allowed: &BTreeSet<NodeId>,
    endpoints: &mut BTreeMap<(String, String), NodeId>,
) -> Result<Option<NodeId>, String> {
    if let Some(node) = endpoints.get(&key) {
        return Ok(Some(*node));
    }
    // Résolution de la clé logique au moment du rappel : un ancien numéro de
    // nœud ne peut pas devenir la preuve d'un autre message après remappage.
    let identity = ConversationIdentity {
        conversation: key.0.clone(),
        ..identity.clone()
    };
    let node = node_id_for_message(substrate, &identity, &key.1)?.filter(|id| allowed.contains(id));
    if let Some(node) = node {
        endpoints.insert(key, node);
    }
    Ok(node)
}

struct ScopedSynapses {
    adjacency: BTreeMap<NodeId, Vec<(NodeId, f64)>>,
    judged: BTreeSet<(NodeId, NodeId)>,
}

impl ScopedSynapses {
    fn from_weights(
        weights: impl IntoIterator<Item = ((NodeId, NodeId), f64)>,
        judged: BTreeSet<(NodeId, NodeId)>,
    ) -> Self {
        let mut adjacency = BTreeMap::<NodeId, Vec<(NodeId, f64)>>::new();
        for ((a, b), weight) in weights {
            if weight > 0.0 {
                let weight = weight.min(1.0);
                adjacency.entry(a).or_default().push((b, weight));
                adjacency.entry(b).or_default().push((a, weight));
            }
        }
        for neighbors in adjacency.values_mut() {
            neighbors.sort_unstable_by(descending_strength);
            neighbors.truncate(MAX_NEIGHBORS);
            // Budget de propagation par nœud : les liens forts se partagent la
            // même énergie sans que les hubs amplifient toute la projection.
            let budget = neighbors
                .iter()
                .map(|(_, weight)| weight)
                .sum::<f64>()
                .max(1.0);
            for (_, weight) in neighbors {
                *weight /= budget;
            }
        }
        Self { adjacency, judged }
    }
}

impl ActivationSource for ScopedSynapses {
    fn neighbors(&self, node: NodeId) -> Vec<(NodeId, f64)> {
        self.adjacency.get(&node).cloned().unwrap_or_default()
    }
}

fn read_event(substrate: &SubstrateStore, node: NodeId) -> Result<FeedbackEvent, String> {
    let value = substrate
        .get_node_property(node, &PropertyKey::new(DATA))
        .ok_or_else(|| format!("association {node:?} : contenu absent"))?;
    let data = value
        .as_str()
        .ok_or_else(|| format!("association {node:?} : contenu invalide"))?;
    serde_json::from_str(data).map_err(|e| format!("association {node:?} : {e}"))
}

fn message_key(message: &MemoryMessageRef) -> (&str, &str) {
    (&message.conversation, &message.id)
}

fn descending_strength(a: &(NodeId, f64), b: &(NodeId, f64)) -> std::cmp::Ordering {
    b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0))
}

pub(crate) fn unix_seconds() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .map_err(|e| format!("association : horloge système invalide ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memoire_conversation::{ObrainConversationMemory, check_memory_write};
    use async_trait::async_trait;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use this_harness::{
        Cancel, ConversationMemory, ConversationMessage, ConversationMessageSource, Delta, Failure,
        Finish, Harness, Limits, MemoryExchange, MemoryQuery, Message, Outcome, Reply, Request,
        Running, Stop, ToolCall, ToolSpec, Toolbox, Transport,
    };

    fn spread_feedback(
        store: &ObrainStore,
        identity: &ConversationIdentity,
        allowed: &BTreeSet<NodeId>,
        seeds: &[(NodeId, f64)],
    ) -> Result<SynapticRecall, String> {
        spread_feedback_with_candidates_at(
            store,
            identity,
            allowed,
            seeds,
            unix_seconds()?,
            &BTreeMap::new(),
        )
    }

    fn exchange(identity: &ConversationIdentity, conversation: &str) -> MemoryExchange {
        MemoryExchange {
            identity: ConversationIdentity {
                conversation: conversation.into(),
                ..identity.clone()
            },
            input_id: 1,
            source: Some(ConversationMessageSource {
                id: format!("message-{conversation}"),
                author: "personne".into(),
            }),
            at_ms: 1_000,
            user: format!("Parole de {conversation}"),
            assistant: None,
            stop: Stop::Done,
        }
    }

    fn message(exchange: &MemoryExchange) -> MemoryMessageRef {
        MemoryMessageRef {
            conversation: exchange.identity.conversation.clone(),
            id: exchange.source.as_ref().unwrap().id.clone(),
        }
    }

    fn publish(store: &ObrainStore, feedback: &MemoryFeedback) -> Result<(), String> {
        publish_at(store, feedback, unix_seconds()?)
    }

    fn publish_at(store: &ObrainStore, feedback: &MemoryFeedback, now: u64) -> Result<(), String> {
        let _guard = lock_memory()?;
        check_memory_write(store)?;
        let substrate = memory_substrate(store)?;
        let resolve = |source: &MemoryMessageRef| {
            let identity = ConversationIdentity {
                conversation: source.conversation.clone(),
                ..feedback.identity.clone()
            };
            node_id_for_message(&substrate, &identity, &source.id)
                .map(|node| node.expect("message inscrit"))
        };
        record_feedback_with_time(
            store,
            feedback,
            resolve(&feedback.first)?,
            resolve(&feedback.second)?,
            Some(now),
        )
    }

    const EPOCH: u64 = 20_000_000;

    fn identity() -> ConversationIdentity {
        ConversationIdentity {
            entity: "équipe".into(),
            scope: "projet".into(),
            conversation: "plan".into(),
            session: "session".into(),
        }
    }

    fn feedback(identity: &ConversationIdentity) -> MemoryFeedback {
        MemoryFeedback {
            id: "confirmation-humaine".into(),
            identity: identity.clone(),
            first: message(&exchange(identity, "plan")),
            second: message(&exchange(identity, "incident")),
            kind: MemoryFeedbackKind::Useful,
        }
    }

    async fn observe_pair(memory: &ObrainConversationMemory, identity: &ConversationIdentity) {
        for (conversation, text) in [
            ("plan", "Accès au bastion"),
            ("incident", "Incident réseau"),
        ] {
            let mut exchange = exchange(identity, conversation);
            exchange.user = text.into();
            memory.observe(&exchange).await.unwrap();
        }
    }

    fn pair(store: &ObrainStore, identity: &ConversationIdentity) -> [NodeId; 2] {
        let substrate = memory_substrate(store).unwrap();
        ["plan", "incident"].map(|conversation| {
            let exchange = exchange(identity, conversation);
            node_id_for_message(&substrate, &exchange.identity, &message(&exchange).id)
                .unwrap()
                .unwrap()
        })
    }

    fn candidates(
        identity: &ConversationIdentity,
        [a, b]: [NodeId; 2],
    ) -> BTreeMap<(String, String), NodeId> {
        let feedback = feedback(identity);
        BTreeMap::from([
            ((feedback.first.conversation, feedback.first.id), a),
            ((feedback.second.conversation, feedback.second.id), b),
        ])
    }

    fn events(store: &ObrainStore) -> Vec<(NodeId, FeedbackEvent)> {
        let substrate = memory_substrate(store).unwrap();
        let mut rows: Vec<_> = substrate
            .nodes_by_label(ASSOCIATION_LABEL)
            .into_iter()
            .map(|node| (node, read_event(&substrate, node).unwrap()))
            .collect();
        rows.sort_by_key(|(node, _)| *node);
        rows
    }

    fn weight(store: &ObrainStore, identity: &ConversationIdentity, now: u64) -> f64 {
        let [a, b] = pair(store, identity);
        scoped_projection(
            store,
            identity,
            &BTreeSet::from([a, b]),
            now,
            &BTreeMap::new(),
        )
        .unwrap()
        .neighbors(a)
        .into_iter()
        .find_map(|(node, weight)| (node == b).then_some(weight))
        .unwrap_or_default()
    }

    #[tokio::test]
    async fn demi_vie_native_et_rejeu_ne_rajeunissent_pas_le_journal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("temps.obrain");
        let identity = identity();
        let feedback = feedback(&identity);
        {
            let store = ObrainStore::open(&path).unwrap();
            let memory = ObrainConversationMemory::new(store.clone());
            observe_pair(&memory, &identity).await;
            publish_at(&store, &feedback, EPOCH).unwrap();
            let before = events(&store);
            assert_eq!(before[0].1.at, EPOCH);
            assert_eq!(weight(&store, &identity, EPOCH), 0.5);
            assert_eq!(weight(&store, &identity, EPOCH + HALF_LIFE.as_secs()), 0.25);
            assert_eq!(
                weight(&store, &identity, EPOCH + 2 * HALF_LIFE.as_secs()),
                0.125
            );

            // Une réponse perdue est réacquittée après 30 jours, sans
            // rafraîchir la date ou le poids, même dans une nouvelle session.
            let mut replay = feedback;
            replay.identity.session = "nouvelle-session".into();
            std::mem::swap(&mut replay.first, &mut replay.second);
            publish_at(&store, &replay, EPOCH + HALF_LIFE.as_secs()).unwrap();
            assert_eq!(events(&store), before);
        }
        // Le même calcul doit fonctionner sur le store réellement RO :
        // aucun entretien, renforcement ni écriture de cache n'est requis.
        let store = ObrainStore::open_read_only(&path).unwrap();
        let before = events(&store);
        let [a, b] = pair(&store, &identity);
        let allowed = BTreeSet::from([a, b]);
        let at_origin = spread_feedback_with_candidates_at(
            &store,
            &identity,
            &allowed,
            &[(a, 1.0)],
            EPOCH,
            &BTreeMap::new(),
        )
        .unwrap();
        assert!(at_origin.judged.is_empty());
        for _ in 0..16 {
            let later = spread_feedback_with_candidates_at(
                &store,
                &identity,
                &allowed,
                &[(a, 1.0)],
                EPOCH + HALF_LIFE.as_secs(),
                &BTreeMap::new(),
            )
            .unwrap();
            assert_eq!(later.anchors, [a]);
            assert_eq!(later.neighbors.len(), 1);
            assert_eq!(later.neighbors[0].0, b);
            assert_eq!(later.neighbors[0].1, at_origin.neighbors[0].1 / 2.0);
        }
        assert_eq!(
            weight(&store, &identity, EPOCH + HISTORY.as_secs()),
            0.03125
        );
        assert_eq!(
            weight(&store, &identity, EPOCH + HISTORY.as_secs() + 1),
            0.0
        );
        assert_eq!(events(&store), before);
    }

    #[tokio::test]
    async fn jugement_protege_meme_sans_diffusion_et_apres_expiration_du_poids() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jugement.obrain");
        let identity = identity();
        {
            let store = ObrainStore::open(&path).unwrap();
            let memory = ObrainConversationMemory::new(store.clone());
            observe_pair(&memory, &identity).await;
            publish_at(&store, &feedback(&identity), EPOCH).unwrap();
            let [a, b] = pair(&store, &identity);
            let recall = spread_feedback_with_candidates_at(
                &store,
                &identity,
                &[a, b].into(),
                &[(a, 1.0)],
                EPOCH,
                &candidates(&identity, [a, b]),
            )
            .unwrap();
            assert_eq!(recall.anchors, [a]);
            assert_eq!(recall.judged, BTreeSet::from([(a.min(b), a.max(b))]));

            let mut reject = feedback(&identity);
            reject.kind = MemoryFeedbackKind::Rejected;
            reject.id = "rejet".into();
            std::mem::swap(&mut reject.first, &mut reject.second);
            publish_at(&store, &reject, EPOCH + 1).unwrap();
        }
        let store = ObrainStore::open_read_only(&path).unwrap();
        let [a, b] = pair(&store, &identity);
        let candidates = candidates(&identity, [a, b]);
        let mut other = candidates.clone();
        let reference = feedback(&identity).second;
        other.remove(&(reference.conversation, reference.id.clone()));
        other.insert(("autre-fil".into(), reference.id), b);
        for now in [EPOCH + 1, EPOCH + HISTORY.as_secs() + 2] {
            let project = |allowed: &BTreeSet<NodeId>, candidates: &BTreeMap<_, _>| {
                spread_feedback_with_candidates_at(
                    &store,
                    &identity,
                    allowed,
                    &[(a, 1.0)],
                    now,
                    candidates,
                )
                .unwrap()
            };
            let allowed = [a, b].into();
            let recall = project(&allowed, &candidates);
            assert!(recall.anchors.is_empty());
            assert!(recall.neighbors.is_empty());
            assert_eq!(recall.judged, BTreeSet::from([(a.min(b), a.max(b))]));
            assert!(project(&[a].into(), &candidates).judged.is_empty());
            assert!(project(&allowed, &other).judged.is_empty());
            assert!(project(&allowed, &BTreeMap::new()).judged.is_empty());
        }
    }

    #[tokio::test]
    async fn horloge_en_retard_ne_gonfle_pas_le_signal_et_perimetres_restent_isoles() {
        let dir = tempfile::tempdir().unwrap();
        let store = ObrainStore::open(dir.path().join("perimetres.obrain")).unwrap();
        let identity = identity();
        let memory = ObrainConversationMemory::new(store.clone());
        observe_pair(&memory, &identity).await;
        publish_at(&store, &feedback(&identity), EPOCH + HALF_LIFE.as_secs()).unwrap();
        assert_eq!(weight(&store, &identity, EPOCH), 0.5);
        let [a, b] = pair(&store, &identity);
        let allowed = BTreeSet::from([a, b]);
        for other in [
            ConversationIdentity {
                entity: "autre-équipe".into(),
                ..identity.clone()
            },
            ConversationIdentity {
                scope: "autre-projet".into(),
                ..identity.clone()
            },
        ] {
            let recalled = spread_feedback_with_candidates_at(
                &store,
                &other,
                &allowed,
                &[(a, 1.0)],
                EPOCH,
                &candidates(&identity, [a, b]),
            )
            .unwrap();
            assert!(recalled.anchors.is_empty());
            assert!(recalled.neighbors.is_empty());
            assert!(recalled.judged.is_empty());
        }
        // La session n'est pas une nouvelle autorité mémoire.
        let reopened = ConversationIdentity {
            session: "réouverture".into(),
            ..identity
        };
        assert_eq!(weight(&store, &reopened, EPOCH), 0.5);
    }

    #[tokio::test]
    async fn ordre_legacy_a_la_seconde_reste_sequentiel_et_non_replicable() {
        // Caractérisation, PAS une loi distribuée : à la même seconde le
        // NodeId départage les événements. Changer cela exige version/migration.
        for (kinds, expected) in [
            (
                [MemoryFeedbackKind::Useful, MemoryFeedbackKind::Rejected],
                0.0,
            ),
            (
                [MemoryFeedbackKind::Rejected, MemoryFeedbackKind::Useful],
                0.5,
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let store = ObrainStore::open(dir.path().join("legacy.obrain")).unwrap();
            let identity = identity();
            let memory = ObrainConversationMemory::new(store.clone());
            observe_pair(&memory, &identity).await;
            for kind in kinds {
                let id = match kind {
                    MemoryFeedbackKind::Useful => "confirmation",
                    MemoryFeedbackKind::Rejected => "rejet",
                };
                publish_at(
                    &store,
                    &MemoryFeedback {
                        id: id.into(),
                        kind,
                        ..feedback(&identity)
                    },
                    EPOCH,
                )
                .unwrap();
            }
            assert_eq!(weight(&store, &identity, EPOCH), expected);
        }
    }

    struct MemoryAt {
        memory: ObrainConversationMemory,
        now: Cell<u64>,
    }

    #[async_trait(?Send)]
    impl ConversationMemory for MemoryAt {
        async fn observe(&self, exchange: &MemoryExchange) -> Result<(), String> {
            self.memory.observe(exchange).await
        }

        async fn recall(&self, query: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String> {
            self.memory
                .recall_with_time(query, Some(self.now.get()))
                .await
        }
    }

    #[derive(Default)]
    struct WitnessTransport(RefCell<Vec<Message>>);

    #[async_trait(?Send)]
    impl Transport for WitnessTransport {
        async fn stream(&self, request: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
            self.0.replace(request.thread());
            Ok(Reply {
                text: "Réponse témoin.".into(),
                finish: Finish::Stop,
                ..Reply::default()
            })
        }
    }

    struct NoTools;

    #[async_trait(?Send)]
    impl Toolbox for NoTools {
        fn specs(&self) -> Vec<ToolSpec> {
            Vec::new()
        }
        async fn call(&self, _: &ToolCall) -> Outcome {
            unreachable!("aucun outil")
        }
    }

    fn request_contains(transport: &WitnessTransport, text: &str) -> bool {
        transport.0.borrow().iter().any(|message| {
            message.text().contains("source=\"conversation_memory\"")
                && message.text().contains(text)
        })
    }

    #[tokio::test]
    async fn expiration_fraiche_jusqua_la_requete_provider_sans_renforcement() {
        let dir = tempfile::tempdir().unwrap();
        let store = ObrainStore::open(dir.path().join("requete.obrain")).unwrap();
        let identity = identity();
        let memory = Rc::new(MemoryAt {
            memory: ObrainConversationMemory::new(store.clone()),
            now: Cell::new(EPOCH),
        });
        observe_pair(&memory.memory, &identity).await;
        publish_at(&store, &feedback(&identity), EPOCH).unwrap();
        // Saturer le rappel lexical ne doit pas chasser la preuve associée.
        for n in 0..12 {
            let mut direct = exchange(&identity, &format!("direct-{n}"));
            direct.at_ms += n + 1;
            direct.user = "Bastion".into();
            memory.observe(&direct).await.unwrap();
        }
        let identity = ConversationIdentity {
            session: "session-provider".into(),
            ..identity
        };
        let transport = Rc::new(WitnessTransport::default());
        let harness = Harness::new(
            "Contexte autorisé uniquement.",
            Limits::default(),
            transport.clone(),
            Rc::new(NoTools),
            |_| {},
        )
        .with_scoped_conversation_memory(memory.clone());
        let before = events(&store);
        for (n, now, associated) in [
            (0, EPOCH, true),
            (1, EPOCH + HALF_LIFE.as_secs(), true),
            (2, EPOCH + HISTORY.as_secs() + 1, false),
        ] {
            memory.now.set(now);
            assert_eq!(
                harness
                    .send_conversation(
                        ConversationMessage {
                            identity: identity.clone(),
                            id: format!("question-{n}"),
                            author: "personne".into(),
                            text: "bastion".into(),
                        },
                        "bastion",
                        Vec::new()
                    )
                    .await,
                Running::Ran(Stop::Done)
            );
            assert_eq!(request_contains(&transport, "Incident réseau"), associated);
            assert_eq!(
                events(&store),
                before,
                "ni lecture ni réponse du provider ne renforcent"
            );
        }
    }

    #[tokio::test]
    async fn propagation_durable_sans_pont_interdit_et_rejeu_sans_renforcement() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("synapses.obrain");
        let identity = ConversationIdentity {
            entity: "équipe".into(),
            scope: "projet".into(),
            conversation: "plan".into(),
            session: "session".into(),
        };
        let a = exchange(&identity, "plan");
        let b = exchange(&identity, "incident");
        let c = exchange(&identity, "résolution");
        let useful = MemoryFeedback {
            id: "premier-retour".into(),
            identity: identity.clone(),
            first: message(&a),
            second: message(&b),
            kind: MemoryFeedbackKind::Useful,
        };
        let bridge = MemoryFeedback {
            id: "second-retour".into(),
            first: message(&b),
            second: message(&c),
            ..useful.clone()
        };
        {
            let store = ObrainStore::open(&db).unwrap();
            let memory = ObrainConversationMemory::new(store.clone());
            for exchange in [&a, &b, &c] {
                memory.observe(exchange).await.unwrap();
            }
            publish(&store, &useful).unwrap();
            publish(&store, &bridge).unwrap();
            let mut replay = useful.clone();
            std::mem::swap(&mut replay.first, &mut replay.second);
            publish(&store, &replay).unwrap();
            replay.kind = MemoryFeedbackKind::Rejected;
            assert!(publish(&store, &replay).is_err());
        }

        let ids = |store: &ObrainStore| -> [NodeId; 3] {
            let substrate = memory_substrate(store).unwrap();
            [&a, &b, &c].map(|exchange| {
                node_id_for_message(&substrate, &exchange.identity, &message(exchange).id)
                    .unwrap()
                    .unwrap()
            })
        };
        {
            let store = ObrainStore::open_read_only(&db).unwrap();
            let [a, b, c] = ids(&store);
            let seeds = [(a, 1.0)];
            let allowed = BTreeSet::from([a, b, c]);
            let recalled = spread_feedback(&store, &identity, &allowed, &seeds).unwrap();
            assert_eq!(recalled.anchors, [a]);
            let recalled: BTreeMap<_, _> = recalled.neighbors.into_iter().collect();
            assert!((0.249..=0.25).contains(&recalled[&b]));
            assert!(recalled[&c] > 0.0);
            assert!(
                spread_feedback(&store, &identity, &BTreeSet::from([a, c]), &seeds)
                    .unwrap()
                    .neighbors
                    .is_empty()
            );
            let private = ConversationIdentity {
                scope: "privé".into(),
                ..identity.clone()
            };
            assert!(
                spread_feedback(&store, &private, &allowed, &seeds)
                    .unwrap()
                    .neighbors
                    .is_empty()
            );
        }
        let store = ObrainStore::open(&db).unwrap();
        for id in ["rejet", "autre-rejet", "troisième-rejet"] {
            publish(
                &store,
                &MemoryFeedback {
                    id: id.into(),
                    kind: MemoryFeedbackKind::Rejected,
                    ..useful.clone()
                },
            )
            .unwrap();
        }
        let [a, b, c] = ids(&store);
        let allowed = BTreeSet::from([a, b, c]);
        let seeds = [(a, 1.0)];
        assert!(
            spread_feedback(&store, &identity, &allowed, &seeds)
                .unwrap()
                .neighbors
                .is_empty()
        );
        publish(
            &store,
            &MemoryFeedback {
                id: "réamorce".into(),
                ..useful
            },
        )
        .unwrap();
        let recalled: BTreeMap<_, _> = spread_feedback(&store, &identity, &allowed, &seeds)
            .unwrap()
            .neighbors
            .into_iter()
            .collect();
        assert!((0.249..=0.25).contains(&recalled[&b]));
        assert!(recalled[&c] > 0.0);
    }
}
