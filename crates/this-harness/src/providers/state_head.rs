//! Exact text and optional state_head on the same private chat endpoint.
//! One instance per supervised session. Never inserted into a routing pool.
use super::{
    Cancel, Code, DecodeTiming, Delta, Failure, PrefillTiming, ProviderClient, Reply, Request,
    Transport, TurnRequest, reply_of,
};
use crate::{
    DeliveredReply, DeliveryOrigin,
    native_recall::{LocalJspace, PrivateUnixEndpoint, RecallError},
};
use async_trait::async_trait;
use futures::future::{Either, select};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};
use this_llm_providers::ChatHead;

#[derive(Clone, PartialEq, Eq)]
pub struct ManifestV1 {
    pub model: String,
    pub weights_digest: String,
    pub tokenizer: String,
    pub rope: String,
    pub backend: String,
    pub build: String,
    pub template: String,
    pub kv_format: String,
    pub window: u32,
    pub kwargs: Value,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Scope {
    pub principal: String,
    pub space: String,
    pub session: String,
    pub conversation: String,
    pub provider: String,
    pub endpoint: PrivateUnixEndpoint,
    pub manifest: ManifestV1,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Source {
    pub proof: String,
    pub revision: String,
    pub provenance: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Proof {
    pub source: Source,
    /// Exact authorized excerpt, in the order selected by the host.
    pub text: String,
}

#[derive(Clone)]
pub struct Lease {
    pub scope: Scope,
    pub generation: String,
    pub expires: Instant,
    pub proofs: Vec<Proof>,
    /// The host invalidates this generation on correction or withdrawal.
    pub revoked: Cancel,
}

#[async_trait(?Send)]
pub trait Authority {
    /// Fresh, authorized Obrain snapshot for this request. None denies the
    /// entire request. An explicitly empty snapshot allows local text alone.
    async fn current(&self, request: &Request) -> Option<Lease>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Text,
    StateHead,
}

pub struct Policy {
    pub mode: Mode,
    pub max_proof_bytes: usize,
    pub output_tokens: u32,
    /// False in paired qualification, to exclude ordinary slot reuse.
    pub reuse_slot: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observation {
    ExactText,
    NoEvidence,
    ReadFullPrompt,
    CachedPrefix,
    Inconclusive,
}

/// Counters are not an import receipt. No IDs, prompt, key or reference.
#[derive(Clone, Debug)]
pub struct Trace {
    pub observation: Observation,
    pub rebuilt: bool,
    pub proofs: usize,
    pub expanded_bytes: usize,
    pub input_tokens: u32,
    pub head_tokens: Option<u64>,
    pub extraction: Option<Duration>,
    pub first_generated: Option<Duration>,
    pub validated: Duration,
    pub prefill: Option<PrefillTiming>,
    pub decode: Option<DecodeTiming>,
}

/// Host-private, associated with this delivery only. Not an authorization
/// to execute a tool or persist an assertion.
pub struct Origin {
    pub scope: Scope,
    pub generation: String,
    pub sources: Vec<Source>,
    pub expires: Instant,
    pub trace: Trace,
}

struct Cached {
    generation: String,
    expires: Instant,
    sources: Vec<Source>,
    head: Rc<ChatHead>,
}

pub struct NativeTurns {
    client: ProviderClient,
    engine: LocalJspace<PrivateUnixEndpoint>,
    scope: Scope,
    policy: Policy,
    authority: Rc<dyn Authority>,
    cache: RefCell<Option<Cached>>,
}

#[derive(Debug)]
enum Error {
    Denied,
    Changed,
    Engine(RecallError),
    Stream,
}

fn valid(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}
fn denied() -> Failure {
    Failure::new(Code::Provider, "reprise locale non autorisée")
}

impl NativeTurns {
    pub fn new(
        client: ProviderClient,
        engine: LocalJspace<PrivateUnixEndpoint>,
        scope: Scope,
        policy: Policy,
        authority: Rc<dyn Authority>,
    ) -> Result<Self, Failure> {
        let m = &scope.manifest;
        if scope.provider.starts_with("pair:")
            || scope.endpoint != engine.endpoint()
            || client.config().id.as_str() != scope.provider
            || client.config().model.as_deref() != Some(m.model.as_str())
            || ![
                &scope.principal,
                &scope.space,
                &scope.session,
                &scope.conversation,
                &scope.provider,
                &m.model,
                &m.weights_digest,
                &m.tokenizer,
                &m.rope,
                &m.backend,
                &m.build,
                &m.template,
                &m.kv_format,
            ]
            .iter()
            .all(|s| valid(s))
            || !m.kwargs.is_object()
            || m.window == 0
            || !(1..=4096).contains(&policy.output_tokens)
            || policy.max_proof_bytes > 1_048_576
        {
            return Err(denied());
        }
        Ok(Self {
            client,
            engine,
            scope,
            policy,
            authority,
            cache: RefCell::new(None),
        })
    }

    async fn snapshot(&self, r: &Request) -> Result<Lease, Error> {
        let l = self.authority.current(r).await.ok_or(Error::Denied)?;
        if l.scope != self.scope
            || !valid(&l.generation)
            || l.revoked.is_cancelled()
            || l.expires <= Instant::now()
            || l.proofs.len() > 64
        {
            return Err(Error::Denied);
        }
        let mut ids = std::collections::HashSet::new();
        let mut bytes = 0usize;
        for proof in &l.proofs {
            let s = &proof.source;
            bytes = bytes.saturating_add(proof.text.len());
            if !valid(&s.proof)
                || !valid(&s.revision)
                || !valid(&s.provenance)
                || !ids.insert(&s.proof)
                || bytes > self.policy.max_proof_bytes
                || proof.text.trim().is_empty()
            {
                return Err(Error::Denied);
            }
        }
        Ok(l)
    }

    async fn check(&self, r: &Request, l: &Lease) -> Result<(), Error> {
        let now = self.snapshot(r).await?;
        if l.revoked.is_cancelled()
            || l.expires <= Instant::now()
            || l.generation != now.generation
            || l.expires != now.expires
            || l.proofs != now.proofs
        {
            return Err(Error::Changed);
        }
        Ok(())
    }

    fn plan(&self, r: &Request, l: &Lease) -> TurnRequest {
        let mut messages = r.openai_messages();
        if !l.proofs.is_empty() {
            let mut prefix = r.system().to_owned();
            for p in &l.proofs {
                if !prefix.is_empty() {
                    prefix.push_str("\n\n");
                }
                prefix.push_str(&p.text);
            }
            if r.system().trim().is_empty() {
                messages
                    .as_array_mut()
                    .expect("thread")
                    .insert(0, json!({"role":"system","content":prefix}));
            } else {
                messages[0]["content"] = json!(prefix);
            }
        }
        let mut req = TurnRequest::new(messages).with_model(Some(&self.scope.manifest.model));
        req.tools = r.openai_tools();
        req.temperature = Some(0.0);
        req.max_output_tokens = Some(self.policy.output_tokens);
        req
    }

    async fn attempt(
        &self,
        r: &Request,
        l: &Lease,
        start: Instant,
        rebuilt: bool,
    ) -> Result<DeliveredReply, Error> {
        let manifest = &self.scope.manifest;
        let sources: Vec<_> = l.proofs.iter().map(|p| p.source.clone()).collect();
        let chat = self
            .plan(r, l)
            .prepare_local(
                &self.client,
                &self.engine,
                &manifest.kwargs,
                manifest.window,
                self.policy.reuse_slot,
            )
            .await
            .map_err(Error::Engine)?;
        let input_tokens = chat.input_tokens();
        self.check(r, l).await?;
        let mut extraction = None;
        let head = if self.policy.mode == Mode::StateHead && !sources.is_empty() {
            let cached = self
                .cache
                .borrow()
                .as_ref()
                .filter(|c| {
                    c.generation == l.generation
                        && c.expires == l.expires
                        && c.sources == sources
                        && chat.matches(&c.head)
                })
                .map(|c| c.head.clone());
            match cached {
                Some(h) => Some(h),
                None => {
                    let at = Instant::now();
                    let head = Rc::new(chat.extract().await.map_err(Error::Engine)?);
                    extraction = Some(at.elapsed());
                    self.check(r, l).await?;
                    *self.cache.borrow_mut() = Some(Cached {
                        generation: l.generation.clone(),
                        expires: l.expires,
                        sources: sources.clone(),
                        head: head.clone(),
                    });
                    Some(head)
                }
            }
        } else {
            None
        };
        let head_tokens = head.as_ref().map(|h| h.tokens());
        let mut turn = chat.open(head.as_deref()).await.map_err(Error::Engine)?;
        // Never leak partial text, tool drafts or reasoning before revalidation.
        let mut first_generated = None;
        while turn.next().await.map_err(|_| Error::Stream)?.is_some() {
            if first_generated.is_none() && turn.first_generated().is_some() {
                first_generated = Some(start.elapsed());
            }
            if l.expires <= Instant::now() {
                return Err(Error::Changed);
            }
        }
        let prefill = turn.prefill_timing();
        let decode = turn.decode_timing();
        let raw = turn.complete().map_err(|_| Error::Stream)?;
        if raw.served.as_deref() != Some(manifest.model.as_str()) {
            return Err(Error::Denied);
        }
        let reply = reply_of(raw).map_err(|_| Error::Stream)?;
        self.check(r, l).await?;
        self.engine.check_endpoint().map_err(Error::Engine)?;
        let observation = match (head_tokens, prefill) {
            (None, _) if sources.is_empty() => Observation::NoEvidence,
            (None, _) => Observation::ExactText,
            (Some(_), Some(t))
                if t.cached_tokens == 0 && t.processed_tokens == u64::from(input_tokens) =>
            {
                Observation::ReadFullPrompt
            }
            (Some(n), Some(t))
                if t.cached_tokens >= n
                    && t.processed_tokens.checked_add(t.cached_tokens)
                        == Some(u64::from(input_tokens)) =>
            {
                Observation::CachedPrefix
            }
            _ => Observation::Inconclusive,
        };
        if observation == Observation::ReadFullPrompt {
            self.cache.borrow_mut().take();
        }
        let trace = Trace {
            observation,
            rebuilt,
            proofs: sources.len(),
            expanded_bytes: l.proofs.iter().map(|p| p.text.len()).sum(),
            input_tokens,
            head_tokens,
            extraction,
            first_generated,
            validated: start.elapsed(),
            prefill,
            decode,
        };
        let origin = Origin {
            scope: self.scope.clone(),
            generation: l.generation.clone(),
            sources,
            expires: l.expires,
            trace,
        };
        Ok(DeliveredReply {
            reply,
            origin: Some(DeliveryOrigin::new(origin)),
        })
    }

    async fn run(&self, r: &Request) -> Result<DeliveredReply, Error> {
        let start = Instant::now();
        if r.provider().is_some_and(|p| p != self.scope.provider)
            || r.model().is_some_and(|m| m != self.scope.manifest.model)
            || r.requires_provider_context_validation()
            || r.is_empty()
            || r.thread() != r.thread_without_conversation_memory()
            || r.thread()
                .iter()
                .any(|m| !m.images().is_empty() || !m.audio().is_empty())
        {
            return Err(Error::Denied);
        }
        for rebuilt in [false, true] {
            let lease = self.snapshot(r).await?;
            let result = match select(
                Box::pin(lease.revoked.cancelled()),
                Box::pin(self.attempt(r, &lease, start, rebuilt)),
            )
            .await
            {
                Either::Left(_) => Err(Error::Changed),
                Either::Right((r, _)) => r,
            };
            if !matches!(result, Err(Error::Changed)) {
                return result;
            }
            self.cache.borrow_mut().take();
        }
        Err(Error::Changed)
    }
}

#[async_trait(?Send)]
impl Transport for NativeTurns {
    fn honors_route(&self) -> bool {
        true
    }
    async fn stream(&self, r: &Request, cancel: &Cancel, delta: Delta) -> Result<Reply, Failure> {
        self.stream_delivered(r, cancel, delta)
            .await
            .map(|d| d.reply)
    }
    async fn stream_delivered(
        &self,
        r: &Request,
        cancel: &Cancel,
        delta: Delta,
    ) -> Result<DeliveredReply, Failure> {
        let result = match select(Box::pin(cancel.cancelled()), Box::pin(self.run(r))).await {
            Either::Left(_) => return Err(Failure::aborted()),
            Either::Right((v, _)) => v,
        };
        if cancel.is_cancelled() {
            return Err(Failure::aborted());
        }
        let delivered = result.map_err(|e| {
            self.cache.borrow_mut().take();
            match e {
                Error::Denied | Error::Changed => denied(),
                Error::Engine(RecallError::Http(status)) => Failure::http(status),
                Error::Engine(RecallError::Input) => {
                    Failure::new(Code::Provider, "budget ou entrée locale refusée")
                }
                Error::Engine(_) | Error::Stream => {
                    Failure::new(Code::Unreadable, "échec de la reprise locale")
                }
            }
        })?;
        if !delivered.reply.text.is_empty() {
            delta(&delivered.reply.text);
        }
        Ok(delivered)
    }
}

mod atelier;
pub use atelier::AtelierTurn;

#[cfg(test)]
mod tests;
