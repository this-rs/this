//! Host admission policy for durable improvements.
//!
//! The trusted host supplies identity, reviewer attestation, a write-once store,
//! and criteria. No caller-supplied criteria, evaluator identity, or raw
//! evaluation can make a durable decision. An admission-specific receipt binds
//! the evaluator, criteria pin and evaluation, even if different criteria can
//! produce identical verdicts. The port is not a network authentication layer.
//!
//! The underlying store and trace ingestion belong to the trusted host; an
//! application must not expose arbitrary store writes or accept a client-supplied
//! host adapter as authentication. Receipt reads remain available to that host.
//!
//! An application cannot finalize through the raw evaluation store:
//!
//! ```compile_fail,E0624
//! use this_harness::{durable::RecoveryStore, persistent_eval::PersistentEval};
//! async fn raw_decision<S: RecoveryStore>(store: &PersistentEval<'_, S>) {
//!     let _ = store.decide("improvement", "evaluation").await;
//! }
//! ```

use serde::{Deserialize, Serialize};

use crate::durable::{RECOVERY_FORMAT, RecoveryKey, RecoveryStore};
use crate::persistent_eval::{
    self as eval, Criterion, EvalError, Improvement, PersistentEval, Subject,
};

/// Host-issued identifier with no relation to the content it names.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct OpaqueId(String);

impl OpaqueId {
    pub fn parse(s: &str) -> Option<Self> {
        let ok = (16..=64).contains(&s.len())
            && s.bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'));
        ok.then(|| Self(s.into()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for OpaqueId {
    type Error = &'static str;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or("invalid opaque identifier")
    }
}

impl From<OpaqueId> for String {
    fn from(value: OpaqueId) -> Self {
        value.0
    }
}

/// Port implemented by the authenticated host. Model output never reaches it.
pub trait AdmissionHost {
    /// The authenticated principal performing the current call.
    fn caller(&self) -> Option<OpaqueId>;
    /// Whether `who` is currently an attested evaluator for this scope.
    fn attested_evaluator(&self, principal: &str, scope: &str, who: &OpaqueId) -> bool;
    /// Authoritative criteria selected by the host for the configured namespace.
    fn pinned_criteria(&self, principal: &str, scope: &str) -> Option<PinnedCriteria>;
    /// A fresh opaque id (random, never derived from content).
    fn issue_id(&self) -> OpaqueId;
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedCriteria {
    pub version: u32,
    pub criteria: Vec<Criterion>,
}

impl PinnedCriteria {
    pub fn pin(&self) -> String {
        let bytes = serde_json::to_vec(self).expect("criteria serialize");
        let mut tagged = b"admission-criteria\0".to_vec();
        tagged.extend(bytes);
        eval::digest(&tagged)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Admission {
    id: OpaqueId,
    improvement: String,
    change: String,
    proposer: OpaqueId,
    criteria: PinnedCriteria,
    pin: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored<T> {
    format: u32,
    kind: String,
    key: RecoveryKey,
    revision: u64,
    value: T,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    id: OpaqueId,
    admission: OpaqueId,
    pin: String,
    reviewer: OpaqueId,
    evaluation: String,
}

const REVIEW: &str = "persistent-admission-review-v1";
const KIND: &str = "persistent-admission-v1";

#[derive(Debug, PartialEq, Eq)]
pub enum AdmissionError<E> {
    Eval(EvalError<E>),
    Store(E),
    Unauthenticated,
    NotAttested,
    SelfEvaluation,
    /// The evaluation was not produced by the pinned criteria.
    CriteriaMismatch,
    Invalid(&'static str),
    Corrupt,
    Missing,
    Conflict,
}

pub struct AdmissionLedger<'a, S: RecoveryStore, H: AdmissionHost> {
    store: &'a S,
    eval: PersistentEval<'a, S>,
    host: &'a H,
    principal: String,
    scope: String,
}

impl<'a, S: RecoveryStore, H: AdmissionHost> AdmissionLedger<'a, S, H> {
    pub fn new(
        store: &'a S,
        host: &'a H,
        principal: &str,
        scope: &str,
    ) -> Result<Self, &'static str> {
        Ok(Self {
            store,
            eval: PersistentEval::new(store, principal, scope)?,
            host,
            principal: principal.into(),
            scope: scope.into(),
        })
    }

    fn key(&self, id: &OpaqueId) -> RecoveryKey {
        RecoveryKey {
            principal: self.principal.clone(),
            scope: self.scope.clone(),
            conversation: format!("peval-admission/{}", id.as_str()),
        }
    }

    fn review_key(&self, id: &OpaqueId) -> RecoveryKey {
        RecoveryKey {
            conversation: format!("peval-admission-review/{}", id.as_str()),
            ..self.key(id)
        }
    }

    async fn store_once<T: Serialize>(
        &self,
        key: RecoveryKey,
        kind: &str,
        value: T,
    ) -> Result<(), AdmissionError<S::Error>> {
        let bytes = serde_json::to_vec(&Stored {
            format: RECOVERY_FORMAT,
            kind: kind.into(),
            key: key.clone(),
            revision: 1,
            value,
        })
        .map_err(|_| AdmissionError::Corrupt)?;
        if !self
            .store
            .compare_and_swap(&key, None, 1, &bytes)
            .await
            .map_err(AdmissionError::Store)?
        {
            return Err(AdmissionError::Conflict);
        }
        Ok(())
    }

    async fn load_once<T: serde::de::DeserializeOwned>(
        &self,
        key: RecoveryKey,
        kind: &str,
    ) -> Result<T, AdmissionError<S::Error>> {
        let bytes = self.store.load(&key).await.map_err(AdmissionError::Store)?;
        let record: Stored<T> = serde_json::from_slice(&bytes.ok_or(AdmissionError::Missing)?)
            .map_err(|_| AdmissionError::Corrupt)?;
        if record.format != RECOVERY_FORMAT
            || record.kind != kind
            || record.key != key
            || record.revision != 1
        {
            return Err(AdmissionError::Corrupt);
        }
        Ok(record.value)
    }

    async fn load(&self, id: &OpaqueId) -> Result<Admission, AdmissionError<S::Error>> {
        let a: Admission = self.load_once(self.key(id), KIND).await?;
        if a.id != *id || a.pin != a.criteria.pin() {
            return Err(AdmissionError::Corrupt);
        }
        Ok(a)
    }

    /// Propose a change and pin the criteria that will judge it. The caller is
    /// the proposer. Write-once: the criteria can never be changed afterwards.
    pub async fn propose(
        &self,
        motivating: &eval::Trace,
        change: &str,
    ) -> Result<OpaqueId, AdmissionError<S::Error>> {
        let proposer = self.host.caller().ok_or(AdmissionError::Unauthenticated)?;
        let criteria = self
            .host
            .pinned_criteria(&self.principal, &self.scope)
            .ok_or(AdmissionError::Invalid("host criteria are not configured"))?;
        if criteria.version == 0 || criteria.criteria.is_empty() {
            return Err(AdmissionError::Invalid(
                "criteria and nonzero version required",
            ));
        }
        let original = Improvement::propose(proposer.as_str(), motivating, change)
            .map_err(AdmissionError::Invalid)?;
        let id = self.host.issue_id();
        let pin = criteria.pin();
        // Two admissions of one underlying change must not share a decision record.
        let bound_change = eval::digest(
            format!(
                "peval-bound-change\0{}\0{pin}\0{}",
                id.as_str(),
                original.change
            )
            .as_bytes(),
        );
        let imp = Improvement::propose(proposer.as_str(), motivating, &bound_change)
            .map_err(AdmissionError::Invalid)?;
        self.eval
            .save_trace(motivating)
            .await
            .map_err(AdmissionError::Eval)?;
        self.eval
            .propose(&imp)
            .await
            .map_err(AdmissionError::Eval)?;
        let key = self.key(&id);
        let admission = Admission {
            id: id.clone(),
            improvement: imp.id,
            change: original.change,
            proposer,
            pin,
            criteria,
        };
        self.store_once(key, KIND, admission).await?;
        Ok(id)
    }

    /// The pin a third party can compare with what was announced.
    pub async fn pin(&self, id: &OpaqueId) -> Result<String, AdmissionError<S::Error>> {
        Ok(self.load(id).await?.pin)
    }

    /// Read the decision for an admission; raw evaluation ID in the status is audit data,
    /// not a credential usable by `decide`. Scope access is controlled by the host.
    pub async fn status(&self, id: &OpaqueId) -> Result<eval::Status, AdmissionError<S::Error>> {
        let a = self.load(id).await?;
        Ok(self
            .eval
            .load_improvement(&a.improvement)
            .await
            .map_err(AdmissionError::Eval)?
            .status)
    }

    /// Evaluate a stored candidate trace with the PINNED criteria. The caller
    /// is the evaluator; no criteria are accepted from it.
    pub async fn evaluate(
        &self,
        id: &OpaqueId,
        candidate_trace: &str,
    ) -> Result<OpaqueId, AdmissionError<S::Error>> {
        let evaluator = self.host.caller().ok_or(AdmissionError::Unauthenticated)?;
        if !self
            .host
            .attested_evaluator(&self.principal, &self.scope, &evaluator)
        {
            return Err(AdmissionError::NotAttested);
        }
        let a = self.load(id).await?;
        if evaluator == a.proposer {
            return Err(AdmissionError::SelfEvaluation);
        }
        let trace = self
            .eval
            .load_trace(candidate_trace)
            .await
            .map_err(AdmissionError::Eval)?;
        let e = eval::evaluate(
            Subject::Improvement(a.improvement.clone()),
            &trace,
            &a.criteria.criteria,
            evaluator.as_str(),
        )
        .map_err(AdmissionError::Invalid)?;
        self.eval
            .save_evaluation(&e)
            .await
            .map_err(AdmissionError::Eval)?;
        let receipt = self.host.issue_id();
        self.store_once(
            self.review_key(&receipt),
            REVIEW,
            Review {
                id: receipt.clone(),
                admission: a.id,
                pin: a.pin,
                reviewer: evaluator,
                evaluation: e.id,
            },
        )
        .await?;
        Ok(receipt)
    }

    /// Decide only on an evaluation that the pinned criteria reproduce exactly,
    /// made by an evaluator still attested now and other than the proposer.
    pub async fn decide(
        &self,
        id: &OpaqueId,
        receipt: &OpaqueId,
    ) -> Result<eval::Status, AdmissionError<S::Error>> {
        let caller = self.host.caller().ok_or(AdmissionError::Unauthenticated)?;
        if !self
            .host
            .attested_evaluator(&self.principal, &self.scope, &caller)
        {
            return Err(AdmissionError::NotAttested);
        }
        let a = self.load(id).await?;
        if caller == a.proposer {
            return Err(AdmissionError::SelfEvaluation);
        }
        let review: Review = self.load_once(self.review_key(receipt), REVIEW).await?;
        if review.id != *receipt || review.admission != a.id || review.pin != a.pin {
            return Err(AdmissionError::CriteriaMismatch);
        }
        if review.reviewer != caller {
            return Err(AdmissionError::NotAttested);
        }
        let e = self
            .eval
            .load_evaluation(&review.evaluation)
            .await
            .map_err(AdmissionError::Eval)?;
        if e.body.evaluator != review.reviewer.as_str() {
            return Err(AdmissionError::CriteriaMismatch);
        }
        let trace = self
            .eval
            .load_trace(&e.body.trace)
            .await
            .map_err(AdmissionError::Eval)?;
        let replay = eval::evaluate(
            Subject::Improvement(a.improvement.clone()),
            &trace,
            &a.criteria.criteria,
            &e.body.evaluator,
        )
        .map_err(AdmissionError::Invalid)?;
        if replay.id != e.id {
            return Err(AdmissionError::CriteriaMismatch);
        }
        let decided = self
            .eval
            .decide(&a.improvement, &review.evaluation)
            .await
            .map_err(AdmissionError::Eval)?;
        Ok(decided.status)
    }
}
