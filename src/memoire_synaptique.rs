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
    let key = format!("{:x}", Sha256::digest(key_bytes));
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
            let event = FeedbackEvent {
                at: unix_seconds()?,
                feedback,
            };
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
}

/// Les graines arrivent dans l'ordre du classement direct.
pub(crate) fn spread_feedback(
    store: &ObrainStore,
    identity: &ConversationIdentity,
    allowed: &BTreeSet<NodeId>,
    seeds: &[(NodeId, f64)],
) -> Result<SynapticRecall, String> {
    if seeds.is_empty() {
        return Ok(SynapticRecall::default());
    }
    let now = unix_seconds()?;
    let graph = scoped_projection(store, identity, allowed, now)?;
    // Les questions nouvellement mémorisées peuvent avoir un bon score lexical.
    // Seules les paroles reliées dans le périmètre peuvent amorcer la diffusion.
    let mut seeded = BTreeSet::new();
    let seeds: Vec<_> = seeds
        .iter()
        .copied()
        .filter(|(node, strength)| {
            strength.is_finite()
                && *strength > 0.0
                && graph.0.contains_key(node)
                && seeded.insert(*node)
        })
        .take(MAX_SEEDS)
        .map(|(node, strength)| (node, strength.min(1.0)))
        .collect();
    if seeds.is_empty() {
        return Ok(SynapticRecall::default());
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
    })
}

fn scoped_projection(
    store: &ObrainStore,
    identity: &ConversationIdentity,
    allowed: &BTreeSet<NodeId>,
    now: u64,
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
    for row in rows {
        let event = read_event(&substrate, row)?;
        let feedback = event.feedback;
        if feedback.identity.entity != identity.entity || feedback.identity.scope != identity.scope
        {
            return Err("association : périmètre incohérent".into());
        }
        if event.at < oldest {
            continue;
        }
        let first = allowed_endpoint(
            &substrate,
            identity,
            &feedback.first,
            allowed,
            &mut endpoints,
        )?;
        let second = allowed_endpoint(
            &substrate,
            identity,
            &feedback.second,
            allowed,
            &mut endpoints,
        )?;
        let (Some(first), Some(second)) = (first, second) else {
            continue;
        };
        if first == second {
            return Err("association : les deux sources désignent le même message".into());
        }
        events.insert(
            (event.at, row),
            (
                feedback.id,
                first.min(second),
                first.max(second),
                feedback.kind,
            ),
        );
        if events.len() > MAX_EVENTS {
            events.pop_first();
        }
    }
    drop(guard);

    let origin = Instant::now();
    let query_at = origin + Duration::from_secs(now - oldest);
    let mut synapses = BTreeMap::<(NodeId, NodeId), Synapse>::new();
    let mut seen = BTreeSet::new();
    for ((at, _), (id, first, second, kind)) in events {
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
    Ok(ScopedSynapses::from_weights(weights))
}

fn allowed_endpoint(
    substrate: &SubstrateStore,
    identity: &ConversationIdentity,
    reference: &MemoryMessageRef,
    allowed: &BTreeSet<NodeId>,
    endpoints: &mut BTreeMap<(String, String), NodeId>,
) -> Result<Option<NodeId>, String> {
    let key = (reference.conversation.clone(), reference.id.clone());
    if let Some(node) = endpoints.get(&key) {
        return Ok(Some(*node));
    }
    // Résolution de la clé logique au moment du rappel : un ancien numéro de
    // nœud ne peut pas devenir la preuve d'un autre message après remappage.
    let identity = ConversationIdentity {
        conversation: reference.conversation.clone(),
        ..identity.clone()
    };
    let node =
        node_id_for_message(substrate, &identity, &reference.id)?.filter(|id| allowed.contains(id));
    if let Some(node) = node {
        endpoints.insert(key, node);
    }
    Ok(node)
}

struct ScopedSynapses(BTreeMap<NodeId, Vec<(NodeId, f64)>>);

impl ScopedSynapses {
    fn from_weights(weights: impl IntoIterator<Item = ((NodeId, NodeId), f64)>) -> Self {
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
        Self(adjacency)
    }
}

impl ActivationSource for ScopedSynapses {
    fn neighbors(&self, node: NodeId) -> Vec<(NodeId, f64)> {
        self.0.get(&node).cloned().unwrap_or_default()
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

fn unix_seconds() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .map_err(|e| format!("association : horloge système invalide ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memoire_conversation::{ObrainConversationMemory, check_memory_write};
    use this_harness::{ConversationMemory, ConversationMessageSource, MemoryExchange, Stop};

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
        record_feedback(
            store,
            feedback,
            resolve(&feedback.first)?,
            resolve(&feedback.second)?,
        )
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
