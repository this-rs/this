//! The providers of a this-rs app: configure them, load their models, budget them,
//! and fit a prompt to what they can hold.
//!
//! ## The shape of the module
//!
//! - [`ProviderConfig`] — one provider, as a user configures it: a preset, a base URL,
//!   a model (or "the one the engine announces"), a credential **reference**, a
//!   context window, a price, a [`Budget`].
//! - [`Hub`] — the registry: the list of providers, the active one, the spending
//!   ledger. It is generic over where the configuration lives ([`ProviderStore`]),
//!   where secrets come from ([`SecretResolver`]) and what time it is ([`Clock`]).
//! - [`ProviderClient`] (feature `http`) — talks to one provider: lists its models,
//!   fits and budgets a request, sends it, settles the real usage. It implements
//!   [`this_llm::Completion`], so an app's harness does not change.
//!
//! - [`ProviderClient::probe`] — one minimal request that says whether a model announced by
//!   the engine really answers for this account ([`ProbeVerdict`]).
//!
//! The chat wire format is OpenAI-compatible (`/models`, `/chat/completions`), which
//! covers Ollama, LM Studio, llama.cpp, vLLM, OpenRouter, DeepSeek and OpenAI.
//!
//! ## What does not travel
//!
//! - A credential is a **reference** ([`this_llm::CredentialRef`]), never a value. A
//!   URL that carries `user:password@` is refused by [`ProviderConfig::validate`].
//! - A [`Secret`] has no `Display` and a redacted `Debug`; it is resolved when a client
//!   is built, held by that client, and never written to a store or a log.
//!
//! ## Budgets are reserved, then settled
//!
//! A request reserves its worst case (estimated input + `max_output_tokens`, priced)
//! before it leaves, and gives back the difference once the engine answers. Two calls
//! in flight cannot both pass a limit that only one of them fits.
//!
//! ## Estimates are conservative and say so
//!
//! Tokens are estimated at three characters each ([`estimate_tokens`]), which
//! overestimates for plain English and is closer to the truth for French, code and
//! JSON. The estimate only decides what is *refused* before sending; the usage recorded
//! afterwards is the one the engine reports, when it reports one.

pub mod audio;
mod budget;
mod config;
mod error;
mod hub;
pub mod images;
mod model;
mod probe;
mod resolver;
mod secret;
mod session;
mod store;

#[cfg(feature = "http")]
mod client;
#[cfg(all(feature = "http", not(target_arch = "wasm32")))]
pub mod jspace;

pub use budget::{BudgetError, Clock, Ledger, SystemClock, Usage};
pub use config::{Budget, ConfigError, Pricing, ProviderConfig, ProviderId};
pub use error::{ErrorKind, ProviderError};
pub use hub::Hub;
pub use model::{
    ContextFit, Modality, ModelInfo, NextPage, ParseError, estimate_tokens, fit, next_page,
    parse_models, resolve_capability,
};
pub use probe::{
    DEFAULT_PROBE_TIMEOUT, MAX_PROBE_CONCURRENCY, ProbeOptions, ProbeVerdict, Refusal,
};
pub use resolver::{
    ResolverMode, ResolverReport, ResolverRequest, ResolverStatus, ResolverTrigger, ResolverVerdict,
};
pub use secret::{Secret, SecretError, SecretResolver, Secrets};
pub use session::{Session, SessionError, SessionSource};
pub use store::{JsonFileStore, MemoryStore, ProviderStore, Snapshot, StoreError};

#[cfg(all(feature = "http", unix))]
pub use client::{ChatHead, LocalChat};
#[cfg(feature = "http")]
pub use client::{
    ChatRequest, ChatResponse, DecodeTiming, Finish, PrefillTiming, ProviderClient, TurnReply,
    TurnRequest,
};
#[cfg(all(feature = "http", not(target_arch = "wasm32")))]
pub use client::{ToolDraft, Turn};

pub use this_llm::{Completion, CredentialRef, ImagePart, ImageSource, Preset};

/// Reads the responding engine instance's declared stream capacity from its `/props` response.
///
/// Pass the HTTP status and JSON body already returned by `ProviderClient::engine_call`
/// for that instance. Only a 2xx response with no top-level `error` field and a
/// positive integer `total_slots` representable as a `u32` is understood. Missing or
/// unrecognized data means unknown (`None`), not one slot. A transport error supplies
/// no declaration.
///
/// This performs no I/O. Keep the result with the instance, not each model it serves:
/// it is neither the number of *free* slots nor an admission decision or limit for the caller.
///
/// ```
/// use this_llm_providers::declared_engine_slots;
/// use serde_json::json;
///
/// let props = json!({"total_slots": 4});
/// assert_eq!(declared_engine_slots(200, &props).map(|n| n.get()), Some(4));
/// assert_eq!(declared_engine_slots(503, &props), None);
/// ```
pub fn declared_engine_slots(
    status: u16,
    props: &serde_json::Value,
) -> Option<std::num::NonZeroU32> {
    if !(200..300).contains(&status) || props.get("error").is_some() {
        return None;
    }
    let slots = u32::try_from(props.get("total_slots")?.as_u64()?).ok()?;
    std::num::NonZeroU32::new(slots)
}
