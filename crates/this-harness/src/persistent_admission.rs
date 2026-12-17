//! Admission policy for `persistent_eval` improvements — PROPOSAL, local copy.
//!
//! Gap closed (measured on 6da60fef, `tests/persistent_admission.rs`):
//! `Evaluation` keeps only `(criterion id, verdict)`; neither the criteria nor
//! their version reach the receipt, so `PersistentEval::decide` promotes on a
//! `Pass` obtained with a threshold chosen AFTER seeing the trace.
//!
//! Here, without changing `persistent_eval`:
//! * criteria and their version are pinned in a write-once admission record
//!   BEFORE any evaluation exists;
//! * an evaluation is accepted only if re-running `evaluate` with the pinned
//!   criteria on the stored trace yields the SAME evaluation id — a verdict
//!   produced with any other threshold does not match;
//! * proposer and evaluator come from the host port (authenticated caller),
//!   never from an argument, and are re-attested at decision time;
//! * callers only see host-issued opaque ids; content ids stay internal.
//!
//! Limit: `PersistentEval::decide` stays public. A host that adopts this policy
//! must not expose it (or a follow-up must require the pin inside it).

use serde::{Deserialize, Serialize};

use crate::durable::{RECOVERY_FORMAT, RecoveryKey, RecoveryStore};
use crate::persistent_eval::{
    self as eval, Criterion, EvalError, Improvement, PersistentEval, Subject,
};

/// Host-issued identifier with no relation to the content it names.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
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

/// Port implemented by the authenticated host. Model output never reaches it.
pub trait AdmissionHost {
    /// The authenticated principal performing the current call.
    fn caller(&self) -> Option<OpaqueId>;
    /// Whether `who` is currently an attested evaluator for this scope.
    fn attested_evaluator(&self, who: &OpaqueId) -> bool;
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
    proposer: OpaqueId,
    criteria: PinnedCriteria,
    pin: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    format: u32,
    kind: String,
    key: RecoveryKey,
    revision: u64,
    value: Admission,
}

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
    eval: &'a PersistentEval<'a, S>,
    host: &'a H,
    principal: String,
    scope: String,
}

impl<'a, S: RecoveryStore, H: AdmissionHost> AdmissionLedger<'a, S, H> {
    pub fn new(
        store: &'a S,
        eval: &'a PersistentEval<'a, S>,
        host: &'a H,
        principal: &str,
        scope: &str,
    ) -> Self {
        Self {
            store,
            eval,
            host,
            principal: principal.into(),
            scope: scope.into(),
        }
    }

    fn key(&self, id: &OpaqueId) -> RecoveryKey {
        RecoveryKey {
            principal: self.principal.clone(),
            scope: self.scope.clone(),
            conversation: format!("peval-admission/{}", id.as_str()),
        }
    }

    async fn load(&self, id: &OpaqueId) -> Result<Admission, AdmissionError<S::Error>> {
        let key = self.key(id);
        let bytes = self.store.load(&key).await.map_err(AdmissionError::Store)?;
        let s: Stored = serde_json::from_slice(&bytes.ok_or(AdmissionError::Missing)?)
            .map_err(|_| AdmissionError::Corrupt)?;
        let a = s.value;
        if s.format != RECOVERY_FORMAT
            || s.kind != KIND
            || s.key != key
            || s.revision != 1
            || a.id != *id
            || a.pin != a.criteria.pin()
        {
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
        criteria: PinnedCriteria,
    ) -> Result<OpaqueId, AdmissionError<S::Error>> {
        let proposer = self.host.caller().ok_or(AdmissionError::Unauthenticated)?;
        if criteria.criteria.is_empty() {
            return Err(AdmissionError::Invalid(
                "no criteria: nothing could be proved",
            ));
        }
        let imp = Improvement::propose(proposer.as_str(), motivating, change)
            .map_err(AdmissionError::Invalid)?;
        self.eval
            .save_trace(motivating)
            .await
            .map_err(AdmissionError::Eval)?;
        self.eval
            .propose(&imp)
            .await
            .map_err(AdmissionError::Eval)?;
        let id = self.host.issue_id();
        let key = self.key(&id);
        let admission = Admission {
            id: id.clone(),
            improvement: imp.id,
            proposer,
            pin: criteria.pin(),
            criteria,
        };
        let bytes = serde_json::to_vec(&Stored {
            format: RECOVERY_FORMAT,
            kind: KIND.into(),
            key: key.clone(),
            revision: 1,
            value: admission,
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
        Ok(id)
    }

    /// The pin a third party can compare with what was announced.
    pub async fn pin(&self, id: &OpaqueId) -> Result<String, AdmissionError<S::Error>> {
        Ok(self.load(id).await?.pin)
    }

    /// Evaluate a stored candidate trace with the PINNED criteria. The caller
    /// is the evaluator; no criteria are accepted from it.
    pub async fn evaluate(
        &self,
        id: &OpaqueId,
        candidate_trace: &str,
    ) -> Result<String, AdmissionError<S::Error>> {
        let evaluator = self.host.caller().ok_or(AdmissionError::Unauthenticated)?;
        if !self.host.attested_evaluator(&evaluator) {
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
        Ok(e.id)
    }

    /// Decide only on an evaluation that the pinned criteria reproduce exactly,
    /// made by an evaluator still attested now and other than the proposer.
    pub async fn decide(
        &self,
        id: &OpaqueId,
        evaluation: &str,
    ) -> Result<eval::Status, AdmissionError<S::Error>> {
        let a = self.load(id).await?;
        let e = self
            .eval
            .load_evaluation(evaluation)
            .await
            .map_err(AdmissionError::Eval)?;
        let who = OpaqueId::parse(&e.body.evaluator).ok_or(AdmissionError::NotAttested)?;
        if !self.host.attested_evaluator(&who) {
            return Err(AdmissionError::NotAttested);
        }
        if who == a.proposer {
            return Err(AdmissionError::SelfEvaluation);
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
            .decide(&a.improvement, evaluation)
            .await
            .map_err(AdmissionError::Eval)?;
        Ok(decided.status)
    }
}
