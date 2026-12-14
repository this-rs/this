//! A host may try one selected Obrain proof on its own local llama-obrain
//! process. The ordinary harness/provider routing path is unaffected.

use std::net::SocketAddr;

pub use this_llm_providers::jspace::{LocalJspace, NativeRecall, RecallError};

/// Opaque host metadata. Populate from an authoritative scoped lookup, not
/// model text. The revision is an immutable proof revision, not a model hash.
#[derive(Clone, PartialEq, Eq)]
pub struct RecallBinding {
    pub principal: String,
    pub space: String,
    pub session: String,
    pub proof: String,
    pub revision: u64,
    pub state_ref: String,
    pub endpoint: SocketAddr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResumeError {
    StaleOrUnauthorized,
    Engine(RecallError),
}

/// Recheck eligibility just before issuing the request and discard the result
/// if the binding has changed by completion. This is not an atomic publication
/// or remote erasure: the owner still controls the delivery/persistence boundary.
pub async fn resume_selected(
    engine: &LocalJspace,
    selected: &RecallBinding,
    prompt: &str,
    max_generate: u16,
    current: impl Fn() -> Option<RecallBinding>,
) -> Result<NativeRecall, ResumeError> {
    if selected.endpoint != engine.endpoint()
        || [
            &selected.principal,
            &selected.space,
            &selected.session,
            &selected.proof,
        ]
        .iter()
        .any(|id| id.trim().is_empty() || id.len() > 256)
        || current().as_ref() != Some(selected)
    {
        return Err(ResumeError::StaleOrUnauthorized);
    }
    let result = engine
        .resume(&selected.state_ref, prompt, max_generate)
        .await;
    if current().as_ref() != Some(selected) {
        return Err(ResumeError::StaleOrUnauthorized);
    }
    result.map_err(ResumeError::Engine)
}
