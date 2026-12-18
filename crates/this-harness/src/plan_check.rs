//! Expected plan → observed execution → first deviation → proposed adjustment,
//! and the call contract for procedure variants. Generic: no application logic,
//! no rendering, no orchestrator, no generator.
//!
//! * A [`Plan`] is what was expected: ordered steps, each with versioned
//!   [`Rule`]s. Its [`Plan::pin`] is a content digest the caller keeps; a plan
//!   that differs from the pin (a looser test) is refused by [`check`].
//! * [`Observed`] events are the facts. The [`Report`] keeps them in separate
//!   sections (`plan` / `facts`) and points at the first deviation: the event
//!   and the versioned rule. A step with no fact is `Incomplete`, never a pass.
//! * The [`Proposal`] is inert: it carries no rule, right or criterion change
//!   and has no way to be applied. It can become an `Improvement` of
//!   `persistent_eval`, which only an independent passing evaluation promotes.
//! * Variants are produced by an injected [`VariantSource`]. This module owns
//!   no generator; it only fixes the call contract and admits a candidate if
//!   it keeps the base steps and the base rules byte for byte.
//!
//! The report reuses `persistent_eval` (`Trace`, `Criterion`, `evaluate`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::persistent_eval::{self as eval, Check, Criterion, Subject};

pub const FORMAT: u32 = 1;
pub const MAX_VARIANTS: usize = 64;
const MAX_ITEMS: usize = 256;

fn label_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':' | b'/'))
}

fn sha(prefix: &str, v: &impl Serialize) -> String {
    let mut bytes = prefix.as_bytes().to_vec();
    bytes.push(0);
    bytes.extend(serde_json::to_vec(v).expect("serializes"));
    eval::digest(&bytes)
}

#[derive(Debug, PartialEq, Eq)]
pub enum CheckError {
    /// The plan is not the one the caller pinned.
    PinMismatch,
    InvalidPlan(&'static str),
    InvalidFact(&'static str),
}

// ------------------------------------------------------------------ Plan

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleRef {
    pub id: String,
    pub version: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuleKind {
    /// Exactly `exactly` events of the step claim the attribution.
    Attribution { exactly: u32 },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub rule: RuleRef,
    pub kind: RuleKind,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub id: String,
    /// Who is expected to act. A variant may change it; rules it may not.
    pub assignee: String,
    pub rules: Vec<Rule>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub format: u32,
    pub id: String,
    pub version: u32,
    pub steps: Vec<Step>,
}

impl Plan {
    fn valid(&self) -> Result<(), &'static str> {
        let ids: BTreeSet<_> = self.steps.iter().map(|s| &s.id).collect();
        if self.format != FORMAT || !label_ok(&self.id) || self.steps.len() > MAX_ITEMS {
            return Err("plan");
        }
        if ids.len() != self.steps.len() {
            return Err("duplicate step");
        }
        for s in &self.steps {
            if !label_ok(&s.id) || !label_ok(&s.assignee) || s.rules.len() > MAX_ITEMS {
                return Err("step");
            }
            if s.rules.iter().any(|r| !label_ok(&r.rule.id)) {
                return Err("rule");
            }
        }
        Ok(())
    }

    /// Content digest of the whole expectation (steps, assignees, rules).
    pub fn pin(&self) -> String {
        sha("plan", self)
    }

    /// Digest of the criteria only (step ids + rules), blind to order/assignee.
    pub fn rules_pin(&self) -> String {
        let m: BTreeMap<_, _> = self.steps.iter().map(|s| (&s.id, &s.rules)).collect();
        sha("rules", &m)
    }

    /// Every difference to `old`. All of them need a human: nothing is applied.
    pub fn diff(&self, old: &Plan) -> Vec<Change> {
        let mut out = vec![];
        if self.version != old.version {
            out.push(Change::Version);
        }
        let (a, b): (BTreeMap<_, _>, BTreeMap<_, _>) = (
            old.steps.iter().map(|s| (&s.id, s)).collect(),
            self.steps.iter().map(|s| (&s.id, s)).collect(),
        );
        for (id, s) in &a {
            match b.get(id) {
                None => out.push(Change::StepRemoved((*id).clone())),
                Some(n) if n.rules != s.rules => out.push(Change::RulesChanged((*id).clone())),
                Some(n) if n.assignee != s.assignee => {
                    out.push(Change::AssigneeChanged((*id).clone()))
                }
                _ => {}
            }
        }
        out.extend(
            b.keys()
                .filter(|k| !a.contains_key(*k))
                .map(|k| Change::StepAdded((*k).clone())),
        );
        out
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Version,
    StepRemoved(String),
    StepAdded(String),
    RulesChanged(String),
    AssigneeChanged(String),
}

// ----------------------------------------------------------------- Facts

/// One observed event. Labels and a logical tick only: no payload.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observed {
    pub id: String,
    pub step: String,
    /// Logical tick supplied by the host. Equal ticks are concurrent.
    pub at: u64,
    pub actor: String,
    /// Whether this event claims the step's attribution.
    pub attributes: bool,
}

// ---------------------------------------------------------------- Report

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deviation {
    pub step: String,
    /// The event at which the plan was first broken; `None` for a shortfall
    /// on a step that has no event to point at.
    pub event: Option<String>,
    pub rule: RuleRef,
    pub expected: u32,
    pub observed: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Conforms,
    Deviates,
    /// Some step has no fact: nothing is proved for it.
    Incomplete,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanSection {
    pub pin: String,
    pub plan: Plan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    /// What was expected.
    pub plan: PlanSection,
    /// What was observed, in canonical order (tick, id).
    pub facts: Vec<Observed>,
    pub status: Status,
    pub first_deviation: Option<Deviation>,
    pub missing_steps: Vec<String>,
    pub proposal: Option<Proposal>,
    /// The `persistent_eval` evaluation of the same facts (receipts only).
    pub evaluation: eval::Evaluation,
    pub trace: eval::Trace,
}

fn attr_metric(step: &str) -> String {
    format!("attributions.{step}")
}

/// Judge `facts` against `plan`, which must be the one the caller pinned.
pub fn check(plan: &Plan, pin: &str, facts: &[Observed]) -> Result<Report, CheckError> {
    plan.valid().map_err(CheckError::InvalidPlan)?;
    if plan.pin() != pin {
        return Err(CheckError::PinMismatch);
    }
    let steps: BTreeSet<_> = plan.steps.iter().map(|s| s.id.as_str()).collect();
    let mut seen = BTreeSet::new();
    for f in facts {
        if !label_ok(&f.id) || !label_ok(&f.step) || !label_ok(&f.actor) {
            return Err(CheckError::InvalidFact("label"));
        }
        if !steps.contains(f.step.as_str()) {
            return Err(CheckError::InvalidFact("unknown step"));
        }
        if !seen.insert(&f.id) {
            return Err(CheckError::InvalidFact("duplicate event"));
        }
    }
    if facts.len() > MAX_ITEMS {
        return Err(CheckError::InvalidFact("too many"));
    }
    let mut facts = facts.to_vec();
    facts.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));

    let mut first = None;
    let mut missing = vec![];
    let mut metrics = BTreeMap::new();
    let mut criteria = vec![];
    for step in &plan.steps {
        let ev: Vec<_> = facts.iter().filter(|f| f.step == step.id).collect();
        if ev.is_empty() {
            missing.push(step.id.clone());
        }
        let n = ev.iter().filter(|f| f.attributes).count() as u32;
        if !ev.is_empty() {
            metrics.insert(attr_metric(&step.id), n as u64);
        }
        for r in &step.rules {
            let RuleKind::Attribution { exactly } = r.kind;
            criteria.push(Criterion {
                id: format!("{}:{}:v{}", r.rule.id, step.id, r.rule.version),
                check: Check::Equals {
                    metric: attr_metric(&step.id),
                    value: exactly as u64,
                },
                min_evidence: 0,
            });
            if ev.is_empty() || n == exactly || first.is_some() {
                continue;
            }
            let event = if n > exactly {
                ev.iter()
                    .filter(|f| f.attributes)
                    .nth(exactly as usize)
                    .map(|f| f.id.clone())
            } else {
                ev.last().map(|f| f.id.clone())
            };
            first = Some(Deviation {
                step: step.id.clone(),
                event,
                rule: r.rule.clone(),
                expected: exactly,
                observed: n,
            });
        }
    }
    let status = if first.is_some() {
        Status::Deviates
    } else if !missing.is_empty() {
        Status::Incomplete
    } else {
        Status::Conforms
    };
    let trace = eval::Trace::new(
        &format!("plan:{}", plan.id),
        match status {
            Status::Conforms => "conforms",
            Status::Deviates => "deviates",
            Status::Incomplete => "incomplete",
        },
        metrics
            .into_iter()
            .chain([("events".to_string(), facts.len() as u64)]),
        facts.iter().map(|f| sha("event", f)).collect(),
    )
    .map_err(CheckError::InvalidFact)?;
    let evaluation = eval::evaluate(
        Subject::Trace(trace.id.clone()),
        &trace,
        &criteria,
        "plan_check",
    )
    .map_err(CheckError::InvalidPlan)?;
    let proposal = first.as_ref().map(Proposal::from_deviation);
    Ok(Report {
        plan: PlanSection {
            pin: pin.into(),
            plan: plan.clone(),
        },
        facts,
        status,
        first_deviation: first,
        missing_steps: missing,
        proposal,
        evaluation,
        trace,
    })
}

// -------------------------------------------------------------- Proposal

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Suggestion {
    /// Make one source the only one allowed to claim the step.
    SerializeAttribution { step: String },
    /// A claim is missing: find who should have made it.
    InvestigateShortfall { step: String },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Applied {
    /// The only value: a proposal never applies itself.
    NotApplied,
}

/// An inert suggestion about the execution. No field can carry a criterion,
/// a right or a rule, and nothing here applies it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub because: Deviation,
    pub suggestion: Suggestion,
    pub applied: Applied,
}

impl Proposal {
    fn from_deviation(d: &Deviation) -> Self {
        let suggestion = if d.observed > d.expected {
            Suggestion::SerializeAttribution {
                step: d.step.clone(),
            }
        } else {
            Suggestion::InvestigateShortfall {
                step: d.step.clone(),
            }
        };
        Self {
            because: d.clone(),
            suggestion,
            applied: Applied::NotApplied,
        }
    }

    pub fn digest(&self) -> String {
        sha("proposal", self)
    }

    /// Register as an `Improvement` of `persistent_eval` (still `Proposed`).
    pub fn into_improvement(
        &self,
        proposer: &str,
        trace: &eval::Trace,
    ) -> Result<eval::Improvement, &'static str> {
        eval::Improvement::propose(proposer, trace, &self.digest())
    }
}

// ----------------------------------------------------------------- Graph

#[derive(Debug, Serialize)]
pub struct GraphNode {
    pub id: String,
    pub kind: &'static str,
}
#[derive(Debug, Serialize)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub rel: &'static str,
}
#[derive(Debug, Serialize)]
pub struct Graph {
    pub format: u32,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

impl Report {
    /// Read-only, stable (sorted) graph export. Mutates nothing.
    pub fn graph(&self) -> Graph {
        let mut nodes = BTreeSet::new();
        let mut edges = BTreeSet::new();
        let rule_id = |r: &RuleRef| format!("rule:{}:v{}", r.id, r.version);
        for s in &self.plan.plan.steps {
            nodes.insert((format!("step:{}", s.id), "step"));
            for r in &s.rules {
                nodes.insert((rule_id(&r.rule), "rule"));
                edges.insert((format!("step:{}", s.id), rule_id(&r.rule), "governed_by"));
            }
        }
        for f in &self.facts {
            nodes.insert((format!("event:{}", f.id), "event"));
            edges.insert((
                format!("event:{}", f.id),
                format!("step:{}", f.step),
                "observed_in",
            ));
        }
        if let Some(d) = &self.first_deviation {
            if let Some(e) = &d.event {
                edges.insert((format!("event:{e}"), rule_id(&d.rule), "violates"));
            } else {
                edges.insert((format!("step:{}", d.step), rule_id(&d.rule), "violates"));
            }
        }
        Graph {
            format: FORMAT,
            nodes: nodes
                .into_iter()
                .map(|(id, kind)| GraphNode { id, kind })
                .collect(),
            edges: edges
                .into_iter()
                .map(|(from, to, rel)| GraphEdge { from, to, rel })
                .collect(),
        }
    }

    pub fn graph_json(&self) -> String {
        serde_json::to_string(&self.graph()).expect("graph serializes")
    }
}

// -------------------------------------------------------------- Variants

/// Call contract of a variant generator. The harness owns NO generator: the
/// host injects one (a deterministic, seeded function, e.g. the shared numeric
/// generator once extracted into this-rs/this). `provenance` is recorded so a
/// provisional stand-in is never mistaken for the real one.
pub trait VariantSource {
    fn provenance(&self) -> &str;
    fn generate(&self, base: &Plan, seed: u64, count: usize) -> Vec<Plan>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    Invalid(&'static str),
    /// Same pin as the base: not a variant.
    Identical,
    /// The set of steps differs from the base.
    StepsChanged,
    /// A rule differs: variants never touch criteria.
    RulesChanged,
}

/// Candidates a source proposed, each admitted or refused with its reason.
pub fn admit(
    base: &Plan,
    source: &dyn VariantSource,
    seed: u64,
    count: usize,
) -> Result<Vec<Result<Plan, Refusal>>, &'static str> {
    if !label_ok(source.provenance()) {
        return Err("provenance");
    }
    base.valid()?;
    let count = count.min(MAX_VARIANTS);
    let ids = |p: &Plan| {
        p.steps
            .iter()
            .map(|s| s.id.clone())
            .collect::<BTreeSet<_>>()
    };
    Ok(source
        .generate(base, seed, count)
        .into_iter()
        .take(count)
        .map(|c| {
            c.valid().map_err(Refusal::Invalid)?;
            if ids(&c) != ids(base) {
                return Err(Refusal::StepsChanged);
            }
            if c.rules_pin() != base.rules_pin() {
                return Err(Refusal::RulesChanged);
            }
            if c.pin() == base.pin() {
                return Err(Refusal::Identical);
            }
            Ok(c)
        })
        .collect())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrialVerdict {
    /// Candidate conformed AND the paired defect was detected.
    Supported,
    /// Candidate observation deviated or was incomplete.
    Refuted,
    /// The paired defect was NOT detected: the test could not fail, so a pass
    /// proves nothing.
    Vacuous,
}

pub struct Trial {
    pub candidate: Report,
    pub counter: Report,
    pub verdict: TrialVerdict,
}

/// candidate → observation → counter-test. `observe` runs the candidate in the
/// host's own (inert or real) executor; `defect` builds the paired observation
/// that is wrong on purpose. Both are judged by the SAME pinned candidate plan.
pub fn trial(
    candidate: &Plan,
    observe: &dyn Fn(&Plan) -> Vec<Observed>,
    defect: &dyn Fn(&Plan) -> Vec<Observed>,
) -> Result<Trial, CheckError> {
    let pin = candidate.pin();
    let c = check(candidate, &pin, &observe(candidate))?;
    let k = check(candidate, &pin, &defect(candidate))?;
    let verdict = if k.status == Status::Conforms {
        TrialVerdict::Vacuous
    } else if c.status == Status::Conforms {
        TrialVerdict::Supported
    } else {
        TrialVerdict::Refuted
    };
    Ok(Trial {
        candidate: c,
        counter: k,
        verdict,
    })
}
