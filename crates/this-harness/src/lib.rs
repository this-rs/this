//! # `this-harness` — la boucle d'agent, branchable
//!
//! Un agent n'est pas un `for` dans un gestionnaire de clic. C'est un **run** :
//! un objectif, des tours, des étapes observées, une raison d'arrêt nommée —
//! et, pendant qu'il tourne, une interface qui continue de vivre.
//!
//! Ce crate tient la boucle. Il ne tient ni le réseau, ni les outils, ni le
//! stockage : trois traits ([`Transport`], [`Toolbox`]) et une sortie
//! d'événements, que l'application fournit. C'est ce qui permet au même crate
//! de faire tourner la conversation dans une page wasm et dans une coquille
//! native, sans deuxième implémentation qui divergera.
//!
//! ## Les deux moitiés de la bidirectionnalité
//!
//! Une discussion est bidirectionnelle quand deux choses sont vraies :
//!
//! ```text
//! [l'agent travaille] --écrit un message--> [file d'attente] --tour suivant--> [l'agent en tient compte]
//! [l'agent travaille] --interrupt--------> [le run s'arrête]  --et le dit----> [Stopped { Cancelled }]
//! ```
//!
//! La première est [`Handle::enqueue`] : écrire pendant un run ne bloque rien,
//! le message part à la frontière du tour. La seconde est
//! [`Handle::interrupt`] : l'arrêt est un état, pas un espoir — le transport le
//! lit pour couper sa connexion, la boucle le lit entre deux outils.
//!
//! ## Ce que la boucle garantit
//!
//! - Un tour qui ne dit rien est relancé, **avec le motif** : un modèle relancé
//!   sans motif répète la même action.
//! - Un refus n'est pas une fin ; un silence n'est pas une fin ; un budget
//!   épuisé est une fin, et elle se dit.
//! - Une réponse tronquée (`finish_reason = length`) n'est pas une conclusion.
//! - Une action qui n'a rien changé à l'état n'est pas un progrès : le
//!   [`Toolbox`] rend une empreinte avant/après, et la boucle la compare.
//! - Tout arrêt passe par un événement [`Event::Stopped`] : l'interface ne
//!   devine jamais pourquoi la bulle s'est arrêtée.
//!
//! ## Exemple
//!
//! ```ignore
//! let harness = Harness::new(brief, Limits::default(), transport, toolbox, move |event| {
//!     match event {
//!         Event::Delta { text } => live.update(|d| d.push_str(&text)),
//!         Event::Stopped { stop, .. } => busy.set(false),
//!         _ => {}
//!     }
//! });
//! // L'interface garde la poignée, pas le harnais.
//! let handle = harness.handle();
//! handle.enqueue("ajoute une alerte de rupture");   // pendant un run : tenu
//! handle.interrupt();                               // ou arrêté, et dit
//! ```

pub mod attribution;
pub(crate) mod batches;
mod catalogue;
mod catalogue_toolbox;
pub mod cognition;
pub mod conformance;
pub mod constraint_proof;
mod context;
pub mod conversation_graph;
mod conversation_memory;
pub(crate) mod delegation;
mod distill;
pub mod durable;
mod embed;
pub mod entry;
mod event;
pub mod exact_smith;
pub mod exec;
mod mcp;
mod mcp_admin;
mod mcp_directory;
#[cfg(all(feature = "providers", not(target_arch = "wasm32")))]
pub mod native_recall;
pub mod notes_denses;
mod openai;
pub mod persistent_admission;
pub mod persistent_eval;
pub mod persistent_goal;
pub mod persistent_guard;
pub mod persistent_wake;
pub mod plan_check;
mod ports;
pub mod pre_action;
#[cfg(all(feature = "providers", not(target_arch = "wasm32")))]
pub mod providers;
pub mod qualification;
mod recall;
/// Pure contracts for private semantic chat search; never wired into agent recall.
pub mod recherche_chat;
mod reserved;
pub mod resource_admission;
pub mod routing;
mod search;
mod session;
mod socle;
mod speech_attribution;
mod usage;
mod wire;

pub use catalogue::{
    AtomicToolRepo, Catalog, CatalogError, CatalogHit, Degrade, Ecrit, MAX_DESCRIPTION_CHARS,
    MAX_NAME_CHARS, MAX_STEPS, MAX_TOOLS, MAX_VERSIONS, MemRepo, POIDS_LEXICAL, POIDS_VECTORIEL,
    RRF_K, Recherche, RecipeStep, SEUIL_VECTORIEL, SIMILAR_MIN, StoredVector, ToolChange, ToolDef,
    ToolDraft, ToolRecord, ToolRepo, ToolStats, ToolStatus, Usage, Voisin, render_args, steps_hash,
    validate_args,
};
pub use catalogue_toolbox::{
    AUTHOR, AUTO_LOAD, CatalogToolbox, DEFAULT_FIND_LIMIT, DEFAULT_MAX_LOADED, FIND, PREFIX,
};
pub use context::{
    Dropped, Fitted, Removal, estimate_request_tokens, estimate_tokens, estimate_tools_tokens, fit,
    removable,
};
pub use conversation_memory::{
    BeliefKey, BeliefOp, BeliefOrigin, BeliefRecord, BeliefRevision, BeliefStatus,
    ConversationIdentity, ConversationMemory, ConversationMessage, ConversationMessageSource,
    MemoryAssertion, MemoryExchange, MemoryFeedback, MemoryFeedbackKind, MemoryMessageRef,
    MemoryQuery, ProofLevel, RevisionOutcome,
};
pub use delegation::{DEFAULT_MAX_DEPTH, DELEGATE, DelegateToolbox};
pub use embed::{
    Embed, EmbedError, EmbeddingModel, SansEmbed, cosinus, vecteur_dense, vectoriser, verifier,
    verifier_espace,
};
pub use entry::{Entry, SalutationEntry, TurnEntry, TurnInput, TurnOrigin, est_salutation};
pub use event::{
    Application, ENVELOPE_VERSION, EnvelopeError, Event, EventEnvelope, EventJson, EventStream,
    EventWire, HintKind, Notice, Notified, Outcome, Pending, Snapshot, UnknownEvent,
};
pub use mcp::{
    DIRECTORY_DESCRIPTION_CHARS, DIRECTORY_ERROR_CHARS, McpLink, McpServer, McpToolbox, ProbedTool,
};
pub use mcp_directory::{
    DirectoryError, MAX_ACTIVE_PAGE, MAX_REMOTE_DESCRIPTION_CHARS, MAX_SCHEMA_BYTES,
    MAX_SCHEMA_DEPTH, MAX_SERVER_VERSIONS, MAX_SERVERS, MAX_TOOLS_PER_SERVER, MAX_TRANSPORT_CHARS,
    McpDirectory, MemDirectory, PROPERTY_DESCRIPTION_CHARS, ServerRecord, ServerStatus,
    ServerVersion, ToolClaim, TransportRef, tool_fingerprint, validate_server_name,
};
pub use ports::{
    Besoin, Cancel, Cancelled, Compactor, DeliveredReply, DeliveryOrigin, Delta, Isolation,
    Permission, ProfilRuntime, Recorder, Recorders, Refus, ToolCallContext, ToolExecution,
    ToolExecutor, Toolbox, Toolboxes, Transport,
};
pub use recall::{Anchors, Citation, Fact, Recall, anchors, rappel, rappel_avec, rappel_cloisonne};
pub use reserved::{RESERVED_NAMES, RESERVED_PREFIXES, is_reserved, reserved_reason};
pub use search::{SearchHit, SearchLink, SearchToolbox};
pub use session::{
    CONTEXT_BUDGET, Clock, Handle, Harness, INTERRUPT_GRACE_MS, KEEP_ALIVE, Limits,
    MAX_QUOTA_FALLBACKS, MAX_RETRIES, NO_PROGRESS_MS, RECORDER_TIMEOUT_MS, RETRY_BACKOFF_MS,
    ROUTER_TIMEOUT_MS, RouteContextBudget, Running, SILENCE_MS, Shared, Sleep, SystemClock,
    TOOL_TIMEOUT_MS, TurnContext, out_hash,
};
pub use speech_attribution::{
    SPEAKER_NAME_MAX, SPEECH_ATTRIBUTION_CONTRACT, SPEECH_ID_MAX, SPEECH_NOTE_MAX, SpeakerPerson,
    SpeakerRecognition, SpeakerTrack, SpeechAttribution, SpeechAttributionRevision, SpeechSegment,
};
pub use usage::{
    LedgerRecorder, LedgerStats, MEM_LEDGER_RUNS, MEM_LEDGER_TOOLS, MEM_LEDGER_TRACES, MemLedger,
    StepFact, StepTrace, TRACE_OUTPUT_CHARS, TRACE_PENDING, TraceBuilder, UsageLedger, run_facts,
    step_fact,
};
pub use wire::{
    AudioPart, AudioSource, Code, ContextOverflow, ContextPlacement, Failure, Finish, ImagePart,
    ImageSource, Message, ModelDown, QUOTA_UNAVAILABLE_MS, QuotaRefusal, QuotaScope, Reply,
    Request, TEMPORARY_UNAVAILABLE_MS, ThreadDefect, TokenUsage, ToolCall, ToolSpec,
    Unavailability, served_matches,
};

/// Le verdict que porte `Event::Stopped`.
pub use this_agent::cite::{Invalidation, Perimetre};
pub use this_agent::evidence::Verdict;
/// Ce qu'un hôte déclare de ses outils ([`Toolbox::declarations`]).
pub use this_agent::evidence::{Declaration, Effect};
/// Les décisions pures de la boucle, réexportées : un utilisateur du harnais a
/// besoin de `Stop` et de `Step` pour lire ce que le harnais raconte.
pub use this_agent::{Decision, DefaultPolicy, Goal, Policy, Run, Step, Stop};

/// L'heure CIVILE du target qui exécute vraiment le code (epoch, en ms).
///
/// C'est l'heure des DATES : un événement horodaté, une échéance à comparer au
/// mur. Elle n'est **pas** une horloge de mesure : un saut (NTP, DST) la fait
/// bondir ou reculer. Pour mesurer un délai (budget, silence, plafonds), le
/// harnais passe par [`Clock::now_mono_ms`], jamais par cette fonction.
///
/// Une page a `Date.now`, une coquille a l'horloge système. Demander l'une à
/// l'autre est une erreur de compilation — d'où deux implémentations et pas
/// une abstraction de plus.
#[cfg(target_arch = "wasm32")]
pub fn now_ms() -> f64 {
    js_sys::Date::now()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duree| duree.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

/// L'heure MONOTONE du target, en millisecondes : pour MESURER un délai, jamais
/// pour dater. Insensible aux sauts de l'horloge civile (NTP, DST) : elle ne
/// recule pas et ne bondit pas.
///
/// En natif, `Instant` — qui n'a pas d'époque, donc on compte depuis le premier
/// appel du processus. La valeur n'a de sens que comparée à elle-même. En wasm,
/// sans `web_sys` (le crate n'en dépend pas), le mieux disponible est
/// `Date.now()` (civile) : l'hôte qui veut un vrai monotone injecte
/// `performance.now()` par [`Harness::with_clock`].
#[cfg(not(target_arch = "wasm32"))]
pub fn mono_now_ms() -> f64 {
    use std::sync::OnceLock;
    static BASE: OnceLock<std::time::Instant> = OnceLock::new();
    let base = *BASE.get_or_init(std::time::Instant::now);
    base.elapsed().as_secs_f64() * 1000.0
}

#[cfg(target_arch = "wasm32")]
pub fn mono_now_ms() -> f64 {
    js_sys::Date::now()
}
