//! Internal event system for real-time notifications
//!
//! The EventBus is the core of the real-time system. It uses `tokio::sync::broadcast`
//! to decouple mutations (REST, GraphQL handlers) from notifications (WebSocket, SSE).
//!
//! # Architecture
//!
//! ```text
//! REST Handler ──┐
//!                ├──▶ EventBus::publish() ──▶ broadcast channel ──▶ WebSocket subscribers
//! GraphQL Handler┘                                                ──▶ SSE subscribers
//! ```
//!
//! # Usage
//!
//! ```rust,ignore
//! let event_bus = EventBus::new(1024);
//!
//! // Subscribe to events
//! let mut rx = event_bus.subscribe();
//!
//! // Publish an event (non-blocking, fire-and-forget)
//! event_bus.publish(FrameworkEvent::Entity(EntityEvent::Created {
//!     entity_type: "order".to_string(),
//!     entity_id: Uuid::new_v4(),
//!     data: json!({"name": "Order #1"}),
//! }));
//!
//! // Receive events
//! if let Ok(event) = rx.recv().await {
//!     println!("Received: {:?}", event);
//! }
//! ```

use crate::events::log::EventLog;
use crate::events::types::SeqNo;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::broadcast;
use tokio::sync::mpsc;
use uuid::Uuid;

/// Events related to entity mutations (create, update, delete)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EntityEvent {
    /// An entity was created
    Created {
        entity_type: String,
        entity_id: Uuid,
        data: serde_json::Value,
    },
    /// An entity was updated
    Updated {
        entity_type: String,
        entity_id: Uuid,
        data: serde_json::Value,
    },
    /// An entity was deleted
    Deleted {
        entity_type: String,
        entity_id: Uuid,
    },
}

/// Events related to link mutations (create, delete)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum LinkEvent {
    /// A link was created between two entities
    Created {
        link_type: String,
        link_id: Uuid,
        source_id: Uuid,
        target_id: Uuid,
        metadata: Option<serde_json::Value>,
    },
    /// A link was deleted
    Deleted {
        link_type: String,
        link_id: Uuid,
        source_id: Uuid,
        target_id: Uuid,
    },
}

/// Cognitive signals from obrain-db (feature-gated behind `obrain-cognitive`)
///
/// These signals represent high-level cognitive observations detected by
/// obrain's graph analysis layers (stigmergy, co-change detection, etc.)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "signal_type", rename_all = "snake_case")]
pub enum CognitiveSignal {
    /// A neural scar was created on a graph node (indicates repeated failure)
    ScarCreated {
        node_id: Uuid,
        scar_type: String,
        description: String,
    },

    /// Co-change pattern detected between nodes (temporal coupling)
    CoChangeDetected { nodes: Vec<Uuid>, strength: f64 },

    /// An episode was learned from a sequence of operations
    EpisodeLearned { episode_id: Uuid, lesson: String },

    /// An anomaly was detected in the graph structure or behavior
    AnomalyDetected {
        node_id: Uuid,
        anomaly_type: String,
        score: f64,
    },

    /// Stigmergic lock-in detected on a path (pheromone intensity above threshold)
    StigmergyLockIn { path: Vec<Uuid>, intensity: f64 },
}

/// Runtime module lifecycle events (`ModuleRuntime`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ModuleEvent {
    /// The module is active (catalog `generation` published).
    Loaded {
        module: String,
        version: String,
        generation: u64,
    },
    /// The module was replaced by another version in one publication.
    Replaced {
        module: String,
        from: String,
        to: String,
        generation: u64,
    },
    /// The module was drained and removed.
    Unloaded {
        module: String,
        version: String,
        generation: u64,
    },
    /// A load was refused (`code` = stable error code); nothing was published.
    Failed { module: String, code: String },
    /// A module operation emitted a signal, attributed by the host.
    Emitted {
        module: String,
        version: String,
        operation: String,
        topic: String,
        payload: serde_json::Value,
    },
}

/// Top-level framework event that wraps entity, link, and cognitive events
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FrameworkEvent {
    /// An entity event
    Entity(EntityEvent),
    /// A link event
    Link(LinkEvent),
    /// A cognitive signal from obrain-db
    Cognitive(CognitiveSignal),
    /// A module was loaded, replaced, unloaded or refused at runtime
    Module(ModuleEvent),
    /// GDPR erasure completed for a tenant
    GdprErasure {
        /// The tenant whose data was erased
        tenant_id: Uuid,
        /// Number of entities deleted
        entities_deleted: usize,
        /// Number of links deleted
        links_deleted: usize,
        /// Number of notifications deleted
        notifications_deleted: usize,
        /// Timestamp of the erasure
        erased_at: chrono::DateTime<chrono::Utc>,
    },
}

impl FrameworkEvent {
    /// Get the timestamp of the event (generated at creation time)
    /// Note: timestamp is added by EventEnvelope, not by the event itself
    pub fn event_kind(&self) -> &str {
        match self {
            FrameworkEvent::Entity(_) => "entity",
            FrameworkEvent::Link(_) => "link",
            FrameworkEvent::Cognitive(_) => "cognitive",
            FrameworkEvent::GdprErasure { .. } => "gdpr_erasure",
            FrameworkEvent::Module(_) => "module",
        }
    }

    /// Get the entity type this event relates to
    pub fn entity_type(&self) -> Option<&str> {
        match self {
            FrameworkEvent::Entity(e) => match e {
                EntityEvent::Created { entity_type, .. }
                | EntityEvent::Updated { entity_type, .. }
                | EntityEvent::Deleted { entity_type, .. } => Some(entity_type),
            },
            FrameworkEvent::Link(_) => None,
            FrameworkEvent::Cognitive(_) => None,
            FrameworkEvent::Module(_) => None,
            FrameworkEvent::GdprErasure { .. } => None,
        }
    }

    /// Get the entity ID this event relates to (if applicable)
    pub fn entity_id(&self) -> Option<Uuid> {
        match self {
            FrameworkEvent::Entity(e) => match e {
                EntityEvent::Created { entity_id, .. }
                | EntityEvent::Updated { entity_id, .. }
                | EntityEvent::Deleted { entity_id, .. } => Some(*entity_id),
            },
            FrameworkEvent::Link(l) => match l {
                LinkEvent::Created { link_id, .. } | LinkEvent::Deleted { link_id, .. } => {
                    Some(*link_id)
                }
            },
            FrameworkEvent::Cognitive(c) => match c {
                CognitiveSignal::ScarCreated { node_id, .. }
                | CognitiveSignal::AnomalyDetected { node_id, .. } => Some(*node_id),
                CognitiveSignal::EpisodeLearned { episode_id, .. } => Some(*episode_id),
                CognitiveSignal::CoChangeDetected { nodes, .. } => nodes.first().copied(),
                CognitiveSignal::StigmergyLockIn { path, .. } => path.first().copied(),
            },
            FrameworkEvent::GdprErasure { tenant_id, .. } => Some(*tenant_id),
            FrameworkEvent::Module(_) => None,
        }
    }

    /// Get the action name (created, updated, deleted)
    pub fn action(&self) -> &str {
        match self {
            FrameworkEvent::Entity(e) => match e {
                EntityEvent::Created { .. } => "created",
                EntityEvent::Updated { .. } => "updated",
                EntityEvent::Deleted { .. } => "deleted",
            },
            FrameworkEvent::Link(l) => match l {
                LinkEvent::Created { .. } => "created",
                LinkEvent::Deleted { .. } => "deleted",
            },
            FrameworkEvent::Cognitive(c) => match c {
                CognitiveSignal::ScarCreated { .. } => "scar_created",
                CognitiveSignal::CoChangeDetected { .. } => "co_change_detected",
                CognitiveSignal::EpisodeLearned { .. } => "episode_learned",
                CognitiveSignal::AnomalyDetected { .. } => "anomaly_detected",
                CognitiveSignal::StigmergyLockIn { .. } => "stigmergy_lock_in",
            },
            FrameworkEvent::GdprErasure { .. } => "erasure",
            FrameworkEvent::Module(m) => match m {
                ModuleEvent::Loaded { .. } => "loaded",
                ModuleEvent::Replaced { .. } => "replaced",
                ModuleEvent::Unloaded { .. } => "unloaded",
                ModuleEvent::Failed { .. } => "failed",
                ModuleEvent::Emitted { .. } => "emitted",
            },
        }
    }
}

/// Envelope wrapping a framework event with metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventEnvelope {
    /// Unique event ID
    pub id: Uuid,
    /// When the event occurred
    pub timestamp: DateTime<Utc>,
    /// The actual event
    pub event: FrameworkEvent,
    /// Sequence number assigned by the EventLog (None if not yet persisted)
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub seq_no: Option<SeqNo>,
    /// Tenant that produced this event (None = no tenant / backward compat)
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub tenant_id: Option<Uuid>,
}

impl EventEnvelope {
    /// Create a new event envelope (no tenant — backward compatible)
    pub fn new(event: FrameworkEvent) -> Self {
        Self {
            id: Uuid::new_v4(),
            timestamp: Utc::now(),
            event,
            seq_no: None,
            tenant_id: None,
        }
    }

    /// Create a new event envelope scoped to a tenant
    pub fn new_with_tenant(event: FrameworkEvent, tenant_id: Uuid) -> Self {
        Self {
            id: Uuid::new_v4(),
            timestamp: Utc::now(),
            event,
            seq_no: None,
            tenant_id: Some(tenant_id),
        }
    }

    /// Get the tenant_id of this envelope
    pub fn tenant_id(&self) -> Option<Uuid> {
        self.tenant_id
    }
}

/// Broadcast-based event bus for the framework
///
/// Uses `tokio::sync::broadcast` which allows multiple receivers and is
/// designed for exactly this kind of pub/sub pattern.
///
/// The bus is cheap to clone (Arc internally) and can be shared across threads.
///
/// # EventLog Bridge
///
/// When an `EventLog` is attached via `with_event_log()`, every published event
/// is also appended to the persistent log. The EventLog becomes the source of
/// truth, while the broadcast channel remains the real-time notification path.
///
/// ```text
/// publish(event) ──┬──▶ broadcast channel (real-time, fire-and-forget)
///                  └──▶ EventLog.append() (persistent, replayable)
/// ```
#[derive(Clone)]
pub struct EventBus {
    sender: broadcast::Sender<EventEnvelope>,
    /// Optional persistent event log (bridge)
    event_log: Option<Arc<dyn EventLog>>,
    /// Serialising writer for the log. `None` when no log is attached.
    append: Option<Arc<AppendQueue>>,
    /// Number of events published through this bus (and its clones) so far.
    ///
    /// It counts publications, whether or not anyone was listening. It only sees writes
    /// that go through this process: a change made elsewhere is not counted.
    revision: Arc<AtomicU64>,
}

/// Serialises appends to the `EventLog`, in publish order.
///
/// # Why a queue and not `tokio::spawn` per event
///
/// `publish` used to spawn one task per event. Two spawned tasks race for the
/// log's internal lock, so the write order was whatever the scheduler decided —
/// contradicting the "durable, ordered, replayable" contract this module
/// advertises, and quietly breaking any replay that assumes causality between
/// events (a link created before the entity it links, etc.).
///
/// One queue, one writer task: `send` is synchronous and FIFO, so the order of
/// `send` is the order of `publish`, and the writer drains it sequentially.
/// `publish` stays non-blocking.
struct AppendQueue {
    tx: mpsc::UnboundedSender<EventEnvelope>,
    /// Taken once, by the writer task. `None` afterwards = the writer is running.
    rx: std::sync::Mutex<Option<mpsc::UnboundedReceiver<EventEnvelope>>>,
}

impl AppendQueue {
    fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            tx,
            rx: std::sync::Mutex::new(Some(rx)),
        }
    }

    /// Start the writer task. Idempotent: every `publish` may call it.
    fn start(&self, log: Arc<dyn EventLog>) {
        let taken = self.rx.lock().ok().and_then(|mut slot| slot.take());
        let Some(rx) = taken else {
            return; // already started
        };

        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(async move {
                    let mut rx = rx;
                    while let Some(envelope) = rx.recv().await {
                        if let Err(e) = log.append(envelope).await {
                            tracing::warn!(error = %e, "failed to append an event to the log");
                        }
                    }
                });
            }
            Err(_) => {
                // No runtime: nothing can drain the queue. Put the receiver back
                // so a publish made from inside a runtime can still start the
                // writer, and say what was lost.
                if let Ok(mut slot) = self.rx.lock() {
                    *slot = Some(rx);
                }
                tracing::warn!("no async runtime: the event was not appended to the event log");
            }
        }
    }
}

impl std::fmt::Debug for EventBus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventBus")
            .field("sender", &self.sender)
            .field("has_event_log", &self.event_log.is_some())
            .finish()
    }
}

impl EventBus {
    /// Create a new EventBus with the given channel capacity
    ///
    /// The capacity determines how many events can be buffered before
    /// slow receivers start losing events (lagged).
    ///
    /// # Arguments
    ///
    /// * `capacity` - Buffer size for the broadcast channel (recommended: 1024)
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity);
        Self {
            sender,
            event_log: None,
            append: None,
            revision: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Attach a persistent EventLog to this bus
    ///
    /// When set, every `publish()` call also appends the event to the log.
    /// The append is queued and written by one task, so the log's order is the
    /// order of `publish` and the publisher never blocks.
    ///
    /// This enables the event flow system to consume events from the durable
    /// log instead of the ephemeral broadcast channel.
    pub fn with_event_log(mut self, event_log: Arc<dyn EventLog>) -> Self {
        self.append = Some(Arc::new(AppendQueue::new()));
        self.event_log = Some(event_log);
        self
    }

    /// Get a reference to the attached EventLog, if any
    pub fn event_log(&self) -> Option<&Arc<dyn EventLog>> {
        self.event_log.as_ref()
    }

    /// Publish an event to all subscribers (no tenant — backward compatible)
    ///
    /// This is non-blocking and will never fail. If there are no subscribers,
    /// the event is simply dropped. If subscribers are lagging, they will
    /// receive a `Lagged` error on their next recv().
    ///
    /// If an EventLog is attached, the event is also appended to the log
    /// asynchronously (fire-and-forget via tokio::spawn).
    ///
    /// Returns the number of broadcast receivers that will receive the event.
    pub fn publish(&self, event: FrameworkEvent) -> usize {
        self.publish_envelope(EventEnvelope::new(event))
    }

    /// Publish an event scoped to a specific tenant
    ///
    /// The tenant_id is attached to the EventEnvelope and can be used by
    /// subscribers (WebSocket, SSE, GraphQL subscriptions) to filter events
    /// per tenant.
    ///
    /// Returns the number of broadcast receivers that will receive the event.
    pub fn publish_for_tenant(&self, event: FrameworkEvent, tenant_id: Uuid) -> usize {
        self.publish_envelope(EventEnvelope::new_with_tenant(event, tenant_id))
    }

    /// Publish a pre-built envelope directly
    ///
    /// Used by the event bridge (inbound) to publish envelopes with a
    /// pre-assigned ID (needed for dedup tracking). Prefer `publish()` or
    /// `publish_for_tenant()` for normal use.
    pub fn publish_envelope_raw(&self, envelope: EventEnvelope) -> usize {
        self.publish_envelope(envelope)
    }

    /// Internal: publish a pre-built envelope
    fn publish_envelope(&self, envelope: EventEnvelope) -> usize {
        self.revision.fetch_add(1, Ordering::AcqRel);
        // If an EventLog is attached, queue a clone for the single writer.
        if let (Some(log), Some(queue)) = (&self.event_log, &self.append) {
            queue.start(log.clone());
            if queue.tx.send(envelope.clone()).is_err() {
                tracing::warn!("the event-log writer is gone: append dropped");
            }
        }

        // send() returns Err only if there are no receivers, which is fine
        self.sender.send(envelope).unwrap_or(0)
    }

    /// Subscribe to events
    ///
    /// Returns a receiver that will get all future events published to the bus.
    /// Events published before this call are not received.
    pub fn subscribe(&self) -> broadcast::Receiver<EventEnvelope> {
        self.sender.subscribe()
    }

    /// Get the current number of active subscribers
    pub fn receiver_count(&self) -> usize {
        self.sender.receiver_count()
    }

    /// The revision: how many events this bus has published so far.
    ///
    /// Two reads with the same value mean no event went through this bus in between. It is
    /// a hint for a client that resynchronises, not a proof that nothing changed: a write
    /// made by another process, or straight to the store, does not move it.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(1024)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_entity_event_created() {
        let event = EntityEvent::Created {
            entity_type: "order".to_string(),
            entity_id: Uuid::new_v4(),
            data: json!({"name": "Order #1"}),
        };

        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["action"], "created");
        assert_eq!(json["entity_type"], "order");
    }

    #[test]
    fn test_link_event_created() {
        let event = LinkEvent::Created {
            link_type: "has_invoice".to_string(),
            link_id: Uuid::new_v4(),
            source_id: Uuid::new_v4(),
            target_id: Uuid::new_v4(),
            metadata: Some(json!({"priority": "high"})),
        };

        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["action"], "created");
        assert_eq!(json["link_type"], "has_invoice");
    }

    #[test]
    fn test_framework_event_entity_type() {
        let event = FrameworkEvent::Entity(EntityEvent::Updated {
            entity_type: "invoice".to_string(),
            entity_id: Uuid::new_v4(),
            data: json!({"status": "paid"}),
        });

        assert_eq!(event.entity_type(), Some("invoice"));
        assert_eq!(event.action(), "updated");
        assert_eq!(event.event_kind(), "entity");
    }

    #[test]
    fn test_framework_event_link() {
        let event = FrameworkEvent::Link(LinkEvent::Deleted {
            link_type: "has_invoice".to_string(),
            link_id: Uuid::new_v4(),
            source_id: Uuid::new_v4(),
            target_id: Uuid::new_v4(),
        });

        assert_eq!(event.entity_type(), None);
        assert_eq!(event.action(), "deleted");
        assert_eq!(event.event_kind(), "link");
    }

    #[test]
    fn test_event_envelope_has_metadata() {
        let event = FrameworkEvent::Entity(EntityEvent::Created {
            entity_type: "order".to_string(),
            entity_id: Uuid::new_v4(),
            data: json!({}),
        });

        let envelope = EventEnvelope::new(event);
        assert!(!envelope.id.is_nil());
        assert!(envelope.timestamp <= Utc::now());
    }

    #[test]
    fn test_event_envelope_serialization_roundtrip() {
        let event = FrameworkEvent::Entity(EntityEvent::Created {
            entity_type: "order".to_string(),
            entity_id: Uuid::new_v4(),
            data: json!({"amount": 42.0}),
        });

        let envelope = EventEnvelope::new(event);
        let json = serde_json::to_string(&envelope).unwrap();
        let deserialized: EventEnvelope = serde_json::from_str(&json).unwrap();

        assert_eq!(envelope.id, deserialized.id);
        assert_eq!(envelope.event.event_kind(), deserialized.event.event_kind());
    }

    #[tokio::test]
    async fn test_event_bus_publish_subscribe() {
        let bus = EventBus::new(16);
        let mut rx = bus.subscribe();

        let entity_id = Uuid::new_v4();
        let event = FrameworkEvent::Entity(EntityEvent::Created {
            entity_type: "order".to_string(),
            entity_id,
            data: json!({"name": "Test Order"}),
        });

        let receivers = bus.publish(event);
        assert_eq!(receivers, 1);

        let received = rx.recv().await.unwrap();
        assert_eq!(received.event.entity_id(), Some(entity_id));
        assert_eq!(received.event.action(), "created");
    }

    #[tokio::test]
    async fn test_event_bus_multiple_subscribers() {
        let bus = EventBus::new(16);
        let mut rx1 = bus.subscribe();
        let mut rx2 = bus.subscribe();

        assert_eq!(bus.receiver_count(), 2);

        let event = FrameworkEvent::Entity(EntityEvent::Deleted {
            entity_type: "order".to_string(),
            entity_id: Uuid::new_v4(),
        });

        let receivers = bus.publish(event);
        assert_eq!(receivers, 2);

        let e1 = rx1.recv().await.unwrap();
        let e2 = rx2.recv().await.unwrap();

        assert_eq!(e1.id, e2.id); // Same event envelope
    }

    #[test]
    fn test_event_bus_publish_without_subscribers() {
        let bus = EventBus::new(16);

        let event = FrameworkEvent::Entity(EntityEvent::Created {
            entity_type: "order".to_string(),
            entity_id: Uuid::new_v4(),
            data: json!({}),
        });

        // Should not panic even with no subscribers
        let receivers = bus.publish(event);
        assert_eq!(receivers, 0);
    }

    #[test]
    fn test_event_bus_default() {
        let bus = EventBus::default();
        assert_eq!(bus.receiver_count(), 0);
    }

    #[test]
    fn test_event_bus_clone() {
        let bus = EventBus::new(16);
        let _rx = bus.subscribe();

        let bus2 = bus.clone();
        assert_eq!(bus2.receiver_count(), 1);

        let _rx2 = bus2.subscribe();
        assert_eq!(bus.receiver_count(), 2);
    }

    #[test]
    fn test_entity_event_deleted_serialization() {
        let entity_id = Uuid::new_v4();
        let event = EntityEvent::Deleted {
            entity_type: "invoice".to_string(),
            entity_id,
        };

        let json = serde_json::to_value(&event).expect("EntityEvent::Deleted should serialize");
        assert_eq!(json["action"], "deleted");
        assert_eq!(json["entity_type"], "invoice");
        assert_eq!(json["entity_id"], entity_id.to_string());
        // Deleted variant should NOT have a "data" field
        assert!(json.get("data").is_none());
    }

    #[test]
    fn test_link_event_deleted_serialization() {
        let link_id = Uuid::new_v4();
        let source_id = Uuid::new_v4();
        let target_id = Uuid::new_v4();
        let event = LinkEvent::Deleted {
            link_type: "ownership".to_string(),
            link_id,
            source_id,
            target_id,
        };

        let json = serde_json::to_value(&event).expect("LinkEvent::Deleted should serialize");
        assert_eq!(json["action"], "deleted");
        assert_eq!(json["link_type"], "ownership");
        assert_eq!(json["link_id"], link_id.to_string());
        assert_eq!(json["source_id"], source_id.to_string());
        assert_eq!(json["target_id"], target_id.to_string());
        // Deleted variant should NOT have metadata
        assert!(json.get("metadata").is_none());
    }

    #[test]
    fn test_framework_event_entity_id_for_link_created() {
        let link_id = Uuid::new_v4();
        let event = FrameworkEvent::Link(LinkEvent::Created {
            link_type: "worker".to_string(),
            link_id,
            source_id: Uuid::new_v4(),
            target_id: Uuid::new_v4(),
            metadata: None,
        });

        // entity_id() on a Link event should return the link_id
        assert_eq!(event.entity_id(), Some(link_id));
        // entity_type() should return None for link events
        assert_eq!(event.entity_type(), None);
    }

    #[test]
    fn test_framework_event_pattern_matching_all_entity_actions() {
        let id = Uuid::new_v4();

        let created = FrameworkEvent::Entity(EntityEvent::Created {
            entity_type: "order".to_string(),
            entity_id: id,
            data: json!({}),
        });
        assert_eq!(created.action(), "created");
        assert_eq!(created.event_kind(), "entity");
        assert_eq!(created.entity_type(), Some("order"));
        assert_eq!(created.entity_id(), Some(id));

        let updated = FrameworkEvent::Entity(EntityEvent::Updated {
            entity_type: "order".to_string(),
            entity_id: id,
            data: json!({"status": "shipped"}),
        });
        assert_eq!(updated.action(), "updated");

        let deleted = FrameworkEvent::Entity(EntityEvent::Deleted {
            entity_type: "order".to_string(),
            entity_id: id,
        });
        assert_eq!(deleted.action(), "deleted");
        assert_eq!(deleted.entity_id(), Some(id));
    }

    #[test]
    fn test_framework_event_pattern_matching_all_link_actions() {
        let link_id = Uuid::new_v4();

        let created = FrameworkEvent::Link(LinkEvent::Created {
            link_type: "driver".to_string(),
            link_id,
            source_id: Uuid::new_v4(),
            target_id: Uuid::new_v4(),
            metadata: Some(json!({"license": "B"})),
        });
        assert_eq!(created.action(), "created");
        assert_eq!(created.event_kind(), "link");
        assert_eq!(created.entity_id(), Some(link_id));

        let deleted = FrameworkEvent::Link(LinkEvent::Deleted {
            link_type: "driver".to_string(),
            link_id,
            source_id: Uuid::new_v4(),
            target_id: Uuid::new_v4(),
        });
        assert_eq!(deleted.action(), "deleted");
        assert_eq!(deleted.event_kind(), "link");
        assert_eq!(deleted.entity_id(), Some(link_id));
    }

    #[tokio::test]
    async fn test_event_bus_without_event_log() {
        let bus = EventBus::new(16);
        assert!(bus.event_log().is_none());

        let mut rx = bus.subscribe();
        bus.publish(FrameworkEvent::Entity(EntityEvent::Created {
            entity_type: "order".to_string(),
            entity_id: Uuid::new_v4(),
            data: json!({}),
        }));

        let received = rx.recv().await.unwrap();
        assert_eq!(received.event.action(), "created");
    }

    #[tokio::test]
    async fn test_event_bus_with_event_log_bridge() {
        use crate::events::log::EventLog;
        use crate::events::memory::InMemoryEventLog;

        let event_log = Arc::new(InMemoryEventLog::new());
        let bus = EventBus::new(16).with_event_log(event_log.clone());

        assert!(bus.event_log().is_some());

        let mut rx = bus.subscribe();

        // Publish an event
        bus.publish(FrameworkEvent::Entity(EntityEvent::Created {
            entity_type: "user".to_string(),
            entity_id: Uuid::new_v4(),
            data: json!({"name": "Alice"}),
        }));

        // Should receive via broadcast
        let received = rx.recv().await.unwrap();
        assert_eq!(received.event.entity_type(), Some("user"));

        // Wait for the spawned task to complete
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        // Event should also be in the EventLog
        assert_eq!(event_log.last_seq_no().await, Some(1));
    }

    #[tokio::test]
    async fn test_event_bus_bridge_multiple_events() {
        use crate::events::log::EventLog;
        use crate::events::memory::InMemoryEventLog;
        use crate::events::types::SeekPosition;
        use tokio_stream::StreamExt;

        let event_log = Arc::new(InMemoryEventLog::new());
        let bus = EventBus::new(16).with_event_log(event_log.clone());

        // Publish 5 events
        for i in 0..5 {
            bus.publish(FrameworkEvent::Entity(EntityEvent::Created {
                entity_type: format!("type_{i}"),
                entity_id: Uuid::new_v4(),
                data: json!({}),
            }));
        }

        // Wait for spawned tasks
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;

        // All events should be in the log
        assert_eq!(event_log.last_seq_no().await, Some(5));

        // Subscribe from beginning and replay
        let stream = event_log
            .subscribe("test", SeekPosition::Beginning)
            .await
            .unwrap();
        let events: Vec<_> = stream.take(5).collect().await;
        assert_eq!(events.len(), 5);
    }

    #[tokio::test]
    async fn test_event_bus_backward_compatible_default() {
        // Default bus has no event_log — same behavior as before
        let bus = EventBus::default();
        assert!(bus.event_log().is_none());
        assert_eq!(bus.receiver_count(), 0);

        // Publishing without subscribers or log should not panic
        let receivers = bus.publish(FrameworkEvent::Entity(EntityEvent::Created {
            entity_type: "order".to_string(),
            entity_id: Uuid::new_v4(),
            data: json!({}),
        }));
        assert_eq!(receivers, 0);
    }

    // --- CognitiveSignal tests ---

    #[test]
    fn test_cognitive_signal_scar_created() {
        let node_id = Uuid::new_v4();
        let event = FrameworkEvent::Cognitive(CognitiveSignal::ScarCreated {
            node_id,
            scar_type: "repeated_failure".to_string(),
            description: "Endpoint /api/orders fails 5x in 1h".to_string(),
        });

        assert_eq!(event.event_kind(), "cognitive");
        assert_eq!(event.action(), "scar_created");
        assert_eq!(event.entity_id(), Some(node_id));
        assert_eq!(event.entity_type(), None);
    }

    #[test]
    fn test_cognitive_signal_co_change_detected() {
        let n1 = Uuid::new_v4();
        let n2 = Uuid::new_v4();
        let event = FrameworkEvent::Cognitive(CognitiveSignal::CoChangeDetected {
            nodes: vec![n1, n2],
            strength: 0.85,
        });

        assert_eq!(event.action(), "co_change_detected");
        assert_eq!(event.entity_id(), Some(n1)); // First node
    }

    #[test]
    fn test_cognitive_signal_co_change_empty_nodes() {
        let event = FrameworkEvent::Cognitive(CognitiveSignal::CoChangeDetected {
            nodes: vec![],
            strength: 0.5,
        });
        assert_eq!(event.entity_id(), None);
    }

    #[test]
    fn test_cognitive_signal_episode_learned() {
        let ep_id = Uuid::new_v4();
        let event = FrameworkEvent::Cognitive(CognitiveSignal::EpisodeLearned {
            episode_id: ep_id,
            lesson: "Retry with backoff works better".to_string(),
        });

        assert_eq!(event.action(), "episode_learned");
        assert_eq!(event.entity_id(), Some(ep_id));
    }

    #[test]
    fn test_cognitive_signal_anomaly_detected() {
        let node_id = Uuid::new_v4();
        let event = FrameworkEvent::Cognitive(CognitiveSignal::AnomalyDetected {
            node_id,
            anomaly_type: "outlier_degree".to_string(),
            score: 0.95,
        });

        assert_eq!(event.action(), "anomaly_detected");
        assert_eq!(event.entity_id(), Some(node_id));
    }

    #[test]
    fn test_cognitive_signal_stigmergy_lock_in() {
        let p1 = Uuid::new_v4();
        let p2 = Uuid::new_v4();
        let event = FrameworkEvent::Cognitive(CognitiveSignal::StigmergyLockIn {
            path: vec![p1, p2],
            intensity: 0.92,
        });

        assert_eq!(event.action(), "stigmergy_lock_in");
        assert_eq!(event.entity_id(), Some(p1));
    }

    #[test]
    fn test_cognitive_signal_stigmergy_empty_path() {
        let event = FrameworkEvent::Cognitive(CognitiveSignal::StigmergyLockIn {
            path: vec![],
            intensity: 0.0,
        });
        assert_eq!(event.entity_id(), None);
    }

    #[test]
    fn test_cognitive_signal_serialization_roundtrip() {
        let event = FrameworkEvent::Cognitive(CognitiveSignal::ScarCreated {
            node_id: Uuid::new_v4(),
            scar_type: "test".to_string(),
            description: "test scar".to_string(),
        });

        let envelope = EventEnvelope::new(event);
        let json = serde_json::to_string(&envelope).unwrap();
        let deserialized: EventEnvelope = serde_json::from_str(&json).unwrap();

        assert_eq!(deserialized.event.event_kind(), "cognitive");
        assert_eq!(deserialized.event.action(), "scar_created");
        assert!(deserialized.tenant_id.is_none());
    }

    // --- tenant_id tests ---

    #[test]
    fn test_envelope_new_has_no_tenant() {
        let envelope = EventEnvelope::new(FrameworkEvent::Entity(EntityEvent::Created {
            entity_type: "order".to_string(),
            entity_id: Uuid::new_v4(),
            data: json!({}),
        }));
        assert!(envelope.tenant_id().is_none());
    }

    #[test]
    fn test_envelope_new_with_tenant() {
        let tenant = Uuid::new_v4();
        let envelope = EventEnvelope::new_with_tenant(
            FrameworkEvent::Entity(EntityEvent::Created {
                entity_type: "order".to_string(),
                entity_id: Uuid::new_v4(),
                data: json!({}),
            }),
            tenant,
        );
        assert_eq!(envelope.tenant_id(), Some(tenant));
    }

    #[test]
    fn test_envelope_tenant_id_serialization_roundtrip() {
        let tenant = Uuid::new_v4();
        let envelope = EventEnvelope::new_with_tenant(
            FrameworkEvent::Entity(EntityEvent::Created {
                entity_type: "x".to_string(),
                entity_id: Uuid::new_v4(),
                data: json!({}),
            }),
            tenant,
        );

        let json = serde_json::to_string(&envelope).unwrap();
        assert!(json.contains("tenant_id"));

        let deserialized: EventEnvelope = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.tenant_id(), Some(tenant));
    }

    #[test]
    fn test_envelope_no_tenant_omitted_in_json() {
        let envelope = EventEnvelope::new(FrameworkEvent::Entity(EntityEvent::Created {
            entity_type: "x".to_string(),
            entity_id: Uuid::new_v4(),
            data: json!({}),
        }));

        let json = serde_json::to_string(&envelope).unwrap();
        // tenant_id should be omitted (skip_serializing_if = None)
        assert!(!json.contains("tenant_id"));
    }

    #[test]
    fn test_envelope_backward_compat_deserialize_without_tenant() {
        // Simulate an old envelope JSON without tenant_id
        let old_json = r#"{
            "id": "00000000-0000-0000-0000-000000000001",
            "timestamp": "2025-01-01T00:00:00Z",
            "event": {
                "kind": "entity",
                "action": "created",
                "entity_type": "order",
                "entity_id": "00000000-0000-0000-0000-000000000002",
                "data": {}
            }
        }"#;

        let envelope: EventEnvelope = serde_json::from_str(old_json).unwrap();
        assert!(envelope.tenant_id().is_none());
    }

    #[tokio::test]
    async fn test_publish_for_tenant() {
        let bus = EventBus::new(16);
        let mut rx = bus.subscribe();

        let tenant = Uuid::new_v4();
        let entity_id = Uuid::new_v4();
        let event = FrameworkEvent::Entity(EntityEvent::Created {
            entity_type: "order".to_string(),
            entity_id,
            data: json!({"amount": 100}),
        });

        let receivers = bus.publish_for_tenant(event, tenant);
        assert_eq!(receivers, 1);

        let received = rx.recv().await.unwrap();
        assert_eq!(received.tenant_id(), Some(tenant));
        assert_eq!(received.event.entity_id(), Some(entity_id));
    }

    #[tokio::test]
    async fn test_publish_without_tenant_backward_compat() {
        let bus = EventBus::new(16);
        let mut rx = bus.subscribe();

        bus.publish(FrameworkEvent::Entity(EntityEvent::Created {
            entity_type: "order".to_string(),
            entity_id: Uuid::new_v4(),
            data: json!({}),
        }));

        let received = rx.recv().await.unwrap();
        assert!(received.tenant_id().is_none());
    }

    #[tokio::test]
    async fn test_publish_for_tenant_cognitive_event() {
        let bus = EventBus::new(16);
        let mut rx = bus.subscribe();

        let tenant = Uuid::new_v4();
        let node_id = Uuid::new_v4();

        bus.publish_for_tenant(
            FrameworkEvent::Cognitive(CognitiveSignal::AnomalyDetected {
                node_id,
                anomaly_type: "spike".to_string(),
                score: 0.99,
            }),
            tenant,
        );

        let received = rx.recv().await.unwrap();
        assert_eq!(received.tenant_id(), Some(tenant));
        assert_eq!(received.event.event_kind(), "cognitive");
        assert_eq!(received.event.entity_id(), Some(node_id));
    }
    /// The log's order must be the publish order.
    ///
    /// With one `tokio::spawn` per event (the previous shape), two spawned tasks
    /// race for the log's lock and the write order is whatever the scheduler
    /// picked.
    ///
    /// **The runtime must be multi-threaded for this test to mean anything.** A
    /// plain `#[tokio::test]` is current-thread, so spawned tasks only run when
    /// the publishing task awaits, and the order is preserved by accident — which
    /// is exactly why the defect went unnoticed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_event_log_keeps_the_publish_order() {
        use crate::events::log::EventLog;
        use crate::events::memory::InMemoryEventLog;
        use crate::events::types::SeekPosition;
        use tokio_stream::StreamExt;

        let event_log = Arc::new(InMemoryEventLog::new());
        let bus = EventBus::new(64).with_event_log(event_log.clone());

        for i in 0..50 {
            bus.publish(FrameworkEvent::Entity(EntityEvent::Created {
                entity_type: format!("type_{i:02}"),
                entity_id: Uuid::new_v4(),
                data: json!({}),
            }));
        }

        // Let the single writer drain the queue.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert_eq!(event_log.last_seq_no().await, Some(50));

        let stream = event_log
            .subscribe("order", SeekPosition::Beginning)
            .await
            .unwrap();
        let events: Vec<_> = stream.take(50).collect().await;
        let seen: Vec<String> = events
            .iter()
            .map(|e| e.event.entity_type().unwrap_or_default().to_string())
            .collect();
        let expected: Vec<String> = (0..50).map(|i| format!("type_{i:02}")).collect();

        assert_eq!(seen, expected, "the log must keep the publish order");
    }

    /// The publisher still never blocks, and many publishers share the queue.
    /// Multi-threaded on purpose, like the order test above.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_publishers_all_reach_the_log() {
        use crate::events::log::EventLog;
        use crate::events::memory::InMemoryEventLog;

        let event_log = Arc::new(InMemoryEventLog::new());
        let bus = EventBus::new(256).with_event_log(event_log.clone());

        let mut handles = Vec::new();
        for _ in 0..8 {
            let bus = bus.clone();
            handles.push(tokio::spawn(async move {
                for _ in 0..25 {
                    bus.publish(FrameworkEvent::Entity(EntityEvent::Created {
                        entity_type: "item".to_string(),
                        entity_id: Uuid::new_v4(),
                        data: json!({}),
                    }));
                }
            }));
        }
        for h in handles {
            h.await.unwrap();
        }

        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert_eq!(
            event_log.last_seq_no().await,
            Some(200),
            "no event may be lost when several tasks publish at once"
        );
    }
}

#[cfg(test)]
mod revision_tests {
    use super::*;

    fn event() -> FrameworkEvent {
        FrameworkEvent::Entity(crate::core::events::EntityEvent::Created {
            entity_type: "order".into(),
            entity_id: Uuid::new_v4(),
            data: serde_json::json!({}),
        })
    }

    #[test]
    fn a_new_bus_starts_at_zero() {
        assert_eq!(EventBus::new(8).revision(), 0);
    }

    #[test]
    fn every_publication_moves_the_revision_even_without_subscribers() {
        let bus = EventBus::new(8);
        bus.publish(event());
        bus.publish(event());
        assert_eq!(bus.revision(), 2);
    }

    #[test]
    fn clones_share_one_counter() {
        let bus = EventBus::new(8);
        let other = bus.clone();
        other.publish(event());
        assert_eq!(bus.revision(), 1);
    }

    #[test]
    fn a_read_without_publication_does_not_move_it() {
        let bus = EventBus::new(8);
        let _ = bus.subscribe();
        assert_eq!(bus.revision(), 0);
        assert_eq!(bus.revision(), 0);
    }
}
