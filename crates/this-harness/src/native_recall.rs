//! A host may try one selected Obrain proof on its own local llama-obrain
//! process. The ordinary harness/provider routing path is unaffected.

pub use this_llm_providers::jspace::{LocalEndpoint, LocalJspace, NativeRecall, RecallError};
#[cfg(unix)]
pub use this_llm_providers::jspace::{NativeStateRef, PrivateUnixEndpoint};

/// Opaque host metadata. Populate from an authoritative scoped lookup, not
/// model text. The revision is an opaque immutable proof revision, not a model hash.
#[derive(Clone, PartialEq, Eq)]
pub struct RecallBinding<E = LocalEndpoint> {
    pub principal: String,
    pub space: String,
    pub session: String,
    pub proof: String,
    pub revision: String,
    pub state_ref: String,
    pub endpoint: E,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResumeError {
    StaleOrUnauthorized,
    Engine(RecallError),
}

/// Recheck eligibility just before issuing the request and discard the result
/// if the binding has changed by completion. This is not an atomic publication
/// or remote erasure: the owner still controls the delivery/persistence boundary.
pub async fn resume_selected<E: Clone + Eq>(
    engine: &LocalJspace<E>,
    selected: &RecallBinding<E>,
    prompt: &str,
    max_generate: u16,
    current: impl Fn() -> Option<RecallBinding<E>>,
) -> Result<NativeRecall, ResumeError> {
    resume_selected_async(engine, selected, prompt, max_generate, async || current()).await
}

/// Async variant for an authority that reads Obrain or checks source
/// visibility asynchronously. Keep the complete version id (e.g. a SHA-256
/// assertion version); reducing it to a counter or prefix loses identity.
/// A failed authority lookup must yield `None`. This still does not make
/// subsequent publication atomic.
pub async fn resume_selected_async<E: Clone + Eq>(
    engine: &LocalJspace<E>,
    selected: &RecallBinding<E>,
    prompt: &str,
    max_generate: u16,
    current: impl AsyncFn() -> Option<RecallBinding<E>>,
) -> Result<NativeRecall, ResumeError> {
    if selected.endpoint != engine.endpoint()
        || [
            &selected.principal,
            &selected.space,
            &selected.session,
            &selected.proof,
            &selected.revision,
        ]
        .iter()
        .any(|id| id.trim().is_empty() || id.len() > 256)
        || current().await.as_ref() != Some(selected)
    {
        return Err(ResumeError::StaleOrUnauthorized);
    }
    let result = engine
        .resume(&selected.state_ref, prompt, max_generate)
        .await;
    if current().await.as_ref() != Some(selected) {
        return Err(ResumeError::StaleOrUnauthorized);
    }
    result.map_err(ResumeError::Engine)
}
