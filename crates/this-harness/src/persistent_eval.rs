//! Persistent traces, evaluations and improvements — receipts only.
//!
//! * A [`Trace`] is a versioned receipt: labels, counters and SHA-256 digests.
//!   It has no free-text field, so no prompt, tool output or secret can be
//!   stored by construction (validated again on load).
//! * An [`Evaluation`] is a verdict of named [`Criterion`]s against a trace's
//!   metrics and evidence digests. A missing metric or missing evidence is
//!   [`Verdict::NoEvidence`], never a pass; any `NoEvidence` makes the whole
//!   evaluation [`Overall::Inconclusive`].
//! * An [`Improvement`] is proposed, then promoted only on a passing evaluation
//!   of that very improvement, made by an evaluator other than its proposer.
//!
//! Storage is the existing [`RecoveryStore`] port (atomic compare-and-swap);
//! no new storage exists here. Traces and evaluations are write-once.
//! Access control, retention and encryption stay host policy.
//!
//! Wiring note: the module only names `crate::durable`; `tests/persistent_eval.rs`
//! includes it by path with a one-line `durable` alias.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::durable::{RECOVERY_FORMAT, RecoveryKey, RecoveryStore};

pub const FORMAT: u32 = 1;
pub const MAX_RECORD_BYTES: usize = 64 * 1024;
const MAX_ITEMS: usize = 256;

#[derive(Debug, PartialEq, Eq)]
pub enum EvalError<E> {
    Store(E),
    /// A field is not a bounded label / digest / counter.
    Invalid(&'static str),
    TooLarge,
    Missing,
    /// Stored bytes differ from a write-once record already present.
    Conflict,
    /// Stored record is corrupt, tampered (id mismatch) or of another format.
    Corrupt,
    UnsupportedFormat(u32),
    NotPromotable(&'static str),
    RevisionExhausted,
}

fn label_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':' | b'/'))
}

fn digest_ok(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// SHA-256 hex of bytes the caller will NOT store (e.g. a tool output).
pub fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn content_id<T: Serialize>(prefix: &str, v: &T) -> String {
    // Struct field order and BTreeMap order make this canonical.
    let bytes = serde_json::to_vec(v).expect("receipt serializes");
    let mut h = Sha256::new();
    h.update(prefix.as_bytes());
    h.update([0]);
    h.update(&bytes);
    hex(&h.finalize())
}

// ---------------------------------------------------------------- Trace

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceBody {
    pub format: u32,
    /// Host-attributed origin of the run (a label, e.g. a run id).
    pub run: String,
    /// Closed vocabulary chosen by the host, e.g. `done`, `cancelled`.
    pub outcome: String,
    pub metrics: BTreeMap<String, u64>,
    /// Digests of evidence held elsewhere; the evidence itself is not stored.
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    pub id: String,
    pub body: TraceBody,
}

impl TraceBody {
    fn check(&self) -> Result<(), &'static str> {
        if self.format != FORMAT {
            return Err("format");
        }
        if !label_ok(&self.run) || !label_ok(&self.outcome) {
            return Err("label");
        }
        if self.metrics.len() > MAX_ITEMS || !self.metrics.keys().all(|k| label_ok(k)) {
            return Err("metric");
        }
        if self.evidence.len() > MAX_ITEMS || !self.evidence.iter().all(|d| digest_ok(d)) {
            return Err("evidence");
        }
        Ok(())
    }
}

impl Trace {
    pub fn new(
        run: &str,
        outcome: &str,
        metrics: impl IntoIterator<Item = (String, u64)>,
        evidence: Vec<String>,
    ) -> Result<Self, &'static str> {
        let body = TraceBody {
            format: FORMAT,
            run: run.into(),
            outcome: outcome.into(),
            metrics: metrics.into_iter().collect(),
            evidence,
        };
        body.check()?;
        Ok(Self {
            id: content_id("trace", &body),
            body,
        })
    }

    fn verify(&self) -> bool {
        self.body.check().is_ok() && self.id == content_id("trace", &self.body)
    }
}

// ------------------------------------------------------------ Evaluation

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Check {
    AtMost { metric: String, bound: u64 },
    AtLeast { metric: String, bound: u64 },
    Equals { metric: String, value: u64 },
    OutcomeIs { outcome: String },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Criterion {
    pub id: String,
    pub check: Check,
    /// If true, the trace must carry at least this many evidence digests.
    pub min_evidence: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
    NoEvidence,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overall {
    Pass,
    Fail,
    Inconclusive,
}

/// What an evaluation is about.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Subject {
    Trace(String),
    Improvement(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationBody {
    pub format: u32,
    pub subject: Subject,
    /// The trace whose metrics were read.
    pub trace: String,
    /// Authenticated by the host, never by model output.
    pub evaluator: String,
    pub verdicts: Vec<(String, Verdict)>,
    pub overall: Overall,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evaluation {
    pub id: String,
    pub body: EvaluationBody,
}

impl EvaluationBody {
    fn check(&self) -> Result<(), &'static str> {
        let sid = match &self.subject {
            Subject::Trace(i) | Subject::Improvement(i) => i,
        };
        if self.format != FORMAT {
            return Err("format");
        }
        if !digest_ok(sid) || !digest_ok(&self.trace) || !label_ok(&self.evaluator) {
            return Err("reference");
        }
        if self.verdicts.len() > MAX_ITEMS || !self.verdicts.iter().all(|(c, _)| label_ok(c)) {
            return Err("verdicts");
        }
        Ok(())
    }
}

fn judge(c: &Criterion, t: &Trace) -> Verdict {
    if (t.body.evidence.len() as u64) < c.min_evidence {
        return Verdict::NoEvidence;
    }
    let cmp = |metric: &str, f: &dyn Fn(u64) -> bool| match t.body.metrics.get(metric) {
        None => Verdict::NoEvidence,
        Some(v) if f(*v) => Verdict::Pass,
        Some(_) => Verdict::Fail,
    };
    match &c.check {
        Check::AtMost { metric, bound } => cmp(metric, &|v| v <= *bound),
        Check::AtLeast { metric, bound } => cmp(metric, &|v| v >= *bound),
        Check::Equals { metric, value } => cmp(metric, &|v| v == *value),
        Check::OutcomeIs { outcome } => {
            if t.body.outcome == *outcome {
                Verdict::Pass
            } else {
                Verdict::Fail
            }
        }
    }
}

/// Judge `trace` against `criteria`. An empty criteria list is inconclusive:
/// nothing was checked, so nothing is proved.
pub fn evaluate(
    subject: Subject,
    trace: &Trace,
    criteria: &[Criterion],
    evaluator: &str,
) -> Result<Evaluation, &'static str> {
    if !trace.verify() {
        return Err("trace");
    }
    if criteria.iter().any(|c| !label_ok(&c.id)) {
        return Err("criterion");
    }
    let verdicts: Vec<_> = criteria
        .iter()
        .map(|c| (c.id.clone(), judge(c, trace)))
        .collect();
    let overall = if verdicts.is_empty() || verdicts.iter().any(|(_, v)| *v == Verdict::NoEvidence)
    {
        // A failure with a gap elsewhere is still a failure worth reporting.
        if verdicts.iter().any(|(_, v)| *v == Verdict::Fail) {
            Overall::Fail
        } else {
            Overall::Inconclusive
        }
    } else if verdicts.iter().any(|(_, v)| *v == Verdict::Fail) {
        Overall::Fail
    } else {
        Overall::Pass
    };
    let body = EvaluationBody {
        format: FORMAT,
        subject,
        trace: trace.id.clone(),
        evaluator: evaluator.into(),
        verdicts,
        overall,
    };
    body.check()?;
    Ok(Evaluation {
        id: content_id("evaluation", &body),
        body,
    })
}

impl Evaluation {
    fn verify(&self) -> bool {
        self.body.check().is_ok() && self.id == content_id("evaluation", &self.body)
    }
}

// ----------------------------------------------------------- Improvement

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Status {
    Proposed,
    Promoted { evaluation: String },
    Rejected { evaluation: String },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Improvement {
    pub format: u32,
    /// Content id of (proposer, trace, change digest).
    pub id: String,
    pub proposer: String,
    /// The trace that motivated the proposal.
    pub trace: String,
    /// Digest of the proposed change, held elsewhere.
    pub change: String,
    pub status: Status,
}

impl Improvement {
    pub fn propose(proposer: &str, trace: &Trace, change: &str) -> Result<Self, &'static str> {
        if !label_ok(proposer) || !digest_ok(change) || !trace.verify() {
            return Err("improvement");
        }
        let id = content_id("improvement", &(proposer, &trace.id, change));
        Ok(Self {
            format: FORMAT,
            id,
            proposer: proposer.into(),
            trace: trace.id.clone(),
            change: change.into(),
            status: Status::Proposed,
        })
    }

    fn verify(&self) -> bool {
        self.format == FORMAT
            && label_ok(&self.proposer)
            && digest_ok(&self.trace)
            && digest_ok(&self.change)
            && self.id == content_id("improvement", &(&self.proposer, &self.trace, &self.change))
    }

    fn storage_revision(&self) -> u64 {
        match self.status {
            Status::Proposed => 1,
            Status::Promoted { .. } | Status::Rejected { .. } => 2,
        }
    }

    /// Decide from an evaluation. Promotion needs: this improvement is the
    /// subject, the verdict is `Pass`, the evaluator is not the proposer. A
    /// `Fail` rejects. `Inconclusive` changes nothing and is an error.
    pub fn decide(&mut self, e: &Evaluation) -> Result<(), &'static str> {
        if self.status != Status::Proposed {
            return Err("already decided");
        }
        if !e.verify() || e.body.subject != Subject::Improvement(self.id.clone()) {
            return Err("evaluation is not of this improvement");
        }
        if e.body.evaluator == self.proposer {
            return Err("evaluator is the proposer");
        }
        if e.body.trace == self.trace {
            return Err("evaluated on the trace that motivated it");
        }
        self.status = match e.body.overall {
            Overall::Pass => Status::Promoted {
                evaluation: e.id.clone(),
            },
            Overall::Fail => Status::Rejected {
                evaluation: e.id.clone(),
            },
            Overall::Inconclusive => return Err("inconclusive evaluation"),
        };
        Ok(())
    }
}

// ----------------------------------------------------------------- Store

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored<T> {
    // The native CAS adapter checks the shared recovery header. The kind
    // distinguishes these receipts from ordinary run checkpoints.
    format: u32,
    kind: StoredKind,
    key: RecoveryKey,
    revision: u64,
    value: T,
}

#[derive(Serialize, Deserialize)]
enum StoredKind {
    #[serde(rename = "persistent-eval-v1")]
    EvaluationReceipt,
}

/// Scoped receipts in a host-provided CAS store. Only pass trusted opaque
/// identifiers and allowlisted metric / outcome labels: syntax bounds alone
/// do not identify secrets embedded in token-shaped strings. Payloads, prompts,
/// tool output and change bodies must remain outside the ledger.
pub struct PersistentEval<'a, S: RecoveryStore> {
    store: &'a S,
    principal: String,
    scope: String,
}

impl<'a, S: RecoveryStore> PersistentEval<'a, S> {
    pub fn new(store: &'a S, principal: &str, scope: &str) -> Result<Self, &'static str> {
        if !label_ok(principal) || !label_ok(scope) {
            return Err("scope");
        }
        Ok(Self {
            store,
            principal: principal.into(),
            scope: scope.into(),
        })
    }

    fn key(&self, kind: &str, id: &str) -> RecoveryKey {
        RecoveryKey {
            principal: self.principal.clone(),
            scope: self.scope.clone(),
            conversation: format!("peval/{kind}/{id}"),
        }
    }

    async fn read<T: for<'d> Deserialize<'d>>(
        &self,
        key: &RecoveryKey,
    ) -> Result<Option<Stored<T>>, EvalError<S::Error>> {
        let Some(bytes) = self.store.load(key).await.map_err(EvalError::Store)? else {
            return Ok(None);
        };
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(EvalError::TooLarge);
        }
        let stored: Stored<T> = serde_json::from_slice(&bytes).map_err(|_| EvalError::Corrupt)?;
        if stored.format != RECOVERY_FORMAT {
            return Err(EvalError::UnsupportedFormat(stored.format));
        }
        if stored.key != *key || stored.revision == 0 {
            return Err(EvalError::Corrupt);
        }
        Ok(Some(stored))
    }

    async fn write<T: Serialize>(
        &self,
        key: &RecoveryKey,
        expected: Option<u64>,
        value: T,
    ) -> Result<bool, EvalError<S::Error>> {
        let revision = expected.map_or(1, |r| r.saturating_add(1));
        if expected == Some(u64::MAX) {
            return Err(EvalError::RevisionExhausted);
        }
        let bytes = serde_json::to_vec(&Stored {
            format: RECOVERY_FORMAT,
            kind: StoredKind::EvaluationReceipt,
            key: key.clone(),
            revision,
            value,
        })
        .map_err(|_| EvalError::Corrupt)?;
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(EvalError::TooLarge);
        }
        self.store
            .compare_and_swap(key, expected, revision, &bytes)
            .await
            .map_err(EvalError::Store)
    }

    /// Write-once. Re-saving identical content is idempotent; the content id
    /// makes a different record under the same key impossible except by tamper.
    async fn put_once<T: Serialize + for<'d> Deserialize<'d> + PartialEq>(
        &self,
        kind: &str,
        id: &str,
        value: T,
    ) -> Result<(), EvalError<S::Error>> {
        let key = self.key(kind, id);
        if self.write(&key, None, &value).await? {
            return Ok(());
        }
        match self.read::<T>(&key).await? {
            Some(s) if s.revision == 1 && s.value == value => Ok(()),
            _ => Err(EvalError::Conflict),
        }
    }

    pub async fn save_trace(&self, t: &Trace) -> Result<(), EvalError<S::Error>> {
        if !t.verify() {
            return Err(EvalError::Invalid("trace"));
        }
        self.put_once("trace", &t.id, t.clone()).await
    }

    pub async fn load_trace(&self, id: &str) -> Result<Trace, EvalError<S::Error>> {
        if !digest_ok(id) {
            return Err(EvalError::Invalid("id"));
        }
        let s = self
            .read::<Trace>(&self.key("trace", id))
            .await?
            .ok_or(EvalError::Missing)?;
        if s.revision != 1 || s.value.id != id || !s.value.verify() {
            return Err(EvalError::Corrupt);
        }
        Ok(s.value)
    }

    pub async fn save_evaluation(&self, e: &Evaluation) -> Result<(), EvalError<S::Error>> {
        if !e.verify() {
            return Err(EvalError::Invalid("evaluation"));
        }
        self.put_once("evaluation", &e.id, e.clone()).await
    }

    pub async fn load_evaluation(&self, id: &str) -> Result<Evaluation, EvalError<S::Error>> {
        if !digest_ok(id) {
            return Err(EvalError::Invalid("id"));
        }
        let s = self
            .read::<Evaluation>(&self.key("evaluation", id))
            .await?
            .ok_or(EvalError::Missing)?;
        if s.revision != 1 || s.value.id != id || !s.value.verify() {
            return Err(EvalError::Corrupt);
        }
        Ok(s.value)
    }

    /// Register a proposal (`Proposed` only; idempotent).
    pub async fn propose(&self, i: &Improvement) -> Result<(), EvalError<S::Error>> {
        if !i.verify() || i.status != Status::Proposed {
            return Err(EvalError::Invalid("improvement"));
        }
        self.put_once("improvement", &i.id, i.clone()).await
    }

    pub async fn load_improvement(&self, id: &str) -> Result<Improvement, EvalError<S::Error>> {
        if !digest_ok(id) {
            return Err(EvalError::Invalid("id"));
        }
        let s = self
            .read::<Improvement>(&self.key("improvement", id))
            .await?
            .ok_or(EvalError::Missing)?;
        if s.revision != s.value.storage_revision() || s.value.id != id || !s.value.verify() {
            return Err(EvalError::Corrupt);
        }
        Ok(s.value)
    }

    /// Promote/reject a stored improvement from a stored evaluation. Both are
    /// re-read from the store (never trusted from the caller), the evaluation's
    /// trace must exist, and the transition is one compare-and-swap, so two
    /// concurrent deciders cannot both win.
    pub(crate) async fn decide(
        &self,
        improvement: &str,
        evaluation: &str,
    ) -> Result<Improvement, EvalError<S::Error>> {
        let key = self.key("improvement", improvement);
        let stored = self
            .read::<Improvement>(&key)
            .await?
            .ok_or(EvalError::Missing)?;
        if stored.revision != stored.value.storage_revision()
            || stored.value.id != improvement
            || !stored.value.verify()
        {
            return Err(EvalError::Corrupt);
        }
        let eval = self.load_evaluation(evaluation).await?;
        self.load_trace(&eval.body.trace).await?;
        let mut next = stored.value;
        next.decide(&eval).map_err(EvalError::NotPromotable)?;
        if !self.write(&key, Some(stored.revision), &next).await? {
            return Err(EvalError::Conflict);
        }
        Ok(next)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "persistent_eval_tests.rs"]
mod tests;
