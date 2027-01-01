//! Active, finite research in the composition solver. The host supplies pure
//! predictions and buys observations. Only the latter become Known premises.
//! A singleton is conditional on a catalogue, never a fact about the world.
mod allocation;
pub use allocation::{Challenge, Comparison};
mod credit;
mod policy;
mod reserve;
use super::composition::{Conclusion, Observation, Part, Problem, Report, Session, Variant};
use crate::resolve::graph::Standing;
pub use credit::TransferCredit;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    Universal,
    Parameter,
    Regime,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Factor {
    pub id: String,
    pub scope: Scope,
    /// Each row can itself denote a composition of hypotheses.
    pub models: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Experiment {
    pub factor: usize,
    pub context: String,
    /// Aligned with Factor::models. No oracle labels.
    pub predictions: Vec<String>,
    /// Exact units per observation, including a failed reading.
    pub cost: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    pub source: String,
    pub value: String,
}

/// A child's predictions require this independently checked parent version.
/// Edges point forward in the catalogue, allowing shared, recursive grafts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Graft {
    pub parent: usize,
    pub model: usize,
    pub child: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Policy {
    Adaptive,
    Fixed,
    InOrder,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Study {
    pub objective: String,
    /// Versions the complete vocabulary, units, predictions and graft contract.
    pub revision: u64,
    pub factors: Vec<Factor>,
    pub pool: Vec<Experiment>,
    pub grafts: Vec<Graft>,
    pub policy: Policy,
    pub lambda: u32,
    pub units: u32,
    /// Total native steps with the same ceiling for checks. Each acquisition
    /// reserves two slices before asking for a label. Unused credit expires.
    pub steps: u64,
    pub slice: u64,
}

fn valid(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 4096
}

impl Study {
    fn validate(&self) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        if !valid(&self.objective)
            || !(1..=32).contains(&self.factors.len())
            || !(1..=32).contains(&self.pool.len())
            || self.grafts.len() > 256
            || !(1..=10_000_000).contains(&self.slice)
            || self.lambda > 1000
        {
            return Err("invalid research contract".into());
        }
        for f in &self.factors {
            if !valid(&f.id)
                || !ids.insert(&f.id)
                || !(2..=32).contains(&f.models.len())
                || f.models.iter().any(|m| !valid(m) || m.len() > 256)
                || f.models.iter().collect::<BTreeSet<_>>().len() != f.models.len()
            {
                return Err("invalid factor or duplicate hypothesis".into());
            }
        }
        for g in &self.grafts {
            if g.parent >= g.child
                || g.child >= self.factors.len()
                || g.model >= self.factors[g.parent].models.len()
            {
                return Err("invalid graft".into());
            }
        }
        let mut seen = BTreeSet::new();
        for p in &self.pool {
            if !self.matches(p)
                || !(1..=1000).contains(&p.cost)
                || !seen.insert((p.factor, &p.context))
            {
                return Err("invalid or duplicate experiment".into());
            }
        }
        Ok(())
    }
    fn matches(&self, p: &Experiment) -> bool {
        valid(&p.context)
            && self
                .factors
                .get(p.factor)
                .is_some_and(|f| f.models.len() == p.predictions.len())
            && p.predictions.iter().all(|s| valid(s))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Certificate {
    pub steps: u64,
    pub checks: u64,
    pub plan: Value,
    pub evidence: Value,
}

impl Certificate {
    fn read(report: &Report) -> Result<Self, String> {
        let work = &report.work;
        Ok(Self {
            steps: work.greedy_steps + work.search_steps + work.proof_steps,
            checks: work.checks,
            plan: report.plan.as_ref().map_or(Value::Null, |p| {
                json!({
                    "selected":p.selected,"usages":p.usages,"cost":p.cost,"bound":p.lower_bound
                })
            }),
            evidence: report.evidence()?.ok_or("missing native proof")?,
        })
    }
}

/// Identified by its zero-based position within this versioned journal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Round {
    pub probe: usize,
    pub sample: Sample,
    pub cost: u32,
    pub methods: Vec<Method>,
    pub alternatives: Value,
    pub selection: Certificate,
    /// Indices of prior observations on the same component and parent reviews.
    pub depends: Vec<usize>,
    pub before: Vec<usize>,
    pub after: Vec<usize>,
    pub refuted: Vec<usize>,
    pub projection: Certificate,
    pub reuse: Reuse,
    pub invalidated: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reuse {
    Suspend,
    Explore,
    NeedsReview,
    Qualified,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    /// Negative receipt for this one probe. Other probes may still answer.
    Probe(String),
    /// The host has verified that a shared precondition is absent for every
    /// probe on this factor in the same immutable study. Never infer this
    /// scope from a timeout, a disagreement, or a retry count.
    Factor(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Event {
    FailedWithdrawal {
        index: usize,
        reason: String,
        error: String,
    },
    Failed {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        factor_wide: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refusal: Option<String>,
        reading: Option<(usize, Sample)>,
        cost: u32,
        selection: Option<Box<policy::Selection>>,
        reason: String,
    },
    /// A paid read without a code, pinned to its negative receipt.
    Refused {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        factor_wide: bool,
        source: String,
        cost: u32,
        selection: Box<policy::Selection>,
    },
    Acquire(Box<Round>),
    Withdraw {
        index: usize,
        reason: String,
        affected: Vec<usize>,
        projection: Certificate,
    },
    Review {
        test: Experiment,
        sample: Sample,
        depends: Vec<usize>,
        accepted: bool,
        affected: Vec<usize>,
    },
    Revoke {
        factor: usize,
        reason: String,
        affected: Vec<usize>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Log {
    schema: u32,
    study: Study,
    events: Vec<Event>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    transfer: Option<credit::Manifest>,
}

#[derive(Clone, Debug)]
struct State {
    live: Vec<usize>,
    readings: Vec<usize>,
    review: Option<usize>,
}

impl State {
    fn initial(f: &Factor) -> Self {
        Self {
            live: (0..f.models.len()).collect(),
            readings: vec![],
            review: None,
        }
    }
}

/// A paid proposal and its work, including a refused operator. Only a
/// successful reading participates in the logical projection.
pub struct Purchase<'a> {
    pub probe: usize,
    pub source: &'a str,
    pub value: Option<&'a str>,
    pub factor_wide: bool,
    pub steps: u64,
    pub checks: u64,
}

/// Event-sourced. Neither a deserialized cache nor a host-provided winner is
/// authoritative. Restore reconstructs every decision against a pinned study.
pub struct Journal {
    log: Log,
    auditing: bool,
    reserved: BTreeSet<String>,
    state: Vec<State>,
    units: u32,
    steps: u64,
}

impl Journal {
    pub fn new(study: Study) -> Result<Self, String> {
        study.validate()?;
        Ok(Self {
            auditing: false,
            reserved: BTreeSet::new(),
            units: study.units,
            steps: study.steps,
            state: study.factors.iter().map(State::initial).collect(),
            log: Log {
                schema: 1,
                study,
                events: vec![],
                transfer: None,
            },
        })
    }

    pub fn remaining(&self) -> (u32, u64) {
        (self.units, self.steps)
    }
    pub fn live(&self, factor: usize) -> Option<&[usize]> {
        self.state.get(factor).map(|s| s.live.as_slice())
    }
    // Keep the historical projection for audit, but do not use a model after
    // an incompatible receipt or failed purchase on this factor.
    fn suspended(&self, factor: usize) -> bool {
        self.log
            .transfer
            .as_ref()
            .is_some_and(|m| m.reserve.is_some())
            && self.log.events.iter().any(|e| {
                matches!(e,
                Event::Failed { selection: Some(s), .. }
                if self.log.study.pool[s.probe].factor == factor)
            })
    }

    /// Predict without asserting a new observation. Disagreement requires
    /// clarification. A blocked graft or inconsistent component abstains too.
    pub fn predict<'a>(&self, test: &'a Experiment) -> Option<&'a str> {
        if !self.log.study.matches(test) || self.suspended(test.factor) {
            return None;
        }
        self.parents(test.factor)?;
        let live = self.live(test.factor)?;
        let value = &test.predictions[*live.first()?];
        live.iter()
            .all(|&i| test.predictions[i] == *value)
            .then_some(value)
    }

    /// Current read set. Historical rounds also include retired readings.
    pub fn readings(&self, factor: usize) -> Option<&[usize]> {
        self.state.get(factor).map(|s| s.readings.as_slice())
    }

    pub fn qualified(&self, factor: usize) -> Option<usize> {
        self.state.get(factor)?.review
    }
    pub fn rounds(&self) -> impl Iterator<Item = (usize, &Round)> {
        self.log
            .events
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match e {
                Event::Acquire(r) => Some((i, r.as_ref())),
                _ => None,
            })
    }
    /// Completed acquisitions and explicit refusals, in purchase order.
    /// Solver failures remain terminal and are not completed purchases.
    pub fn purchases(&self) -> impl Iterator<Item = Purchase<'_>> {
        self.log.events.iter().filter_map(|e| match e {
            Event::Acquire(r) => Some(Purchase {
                probe: r.probe,
                source: &r.sample.source,
                value: Some(&r.sample.value),
                factor_wide: false,
                steps: r.selection.steps + r.projection.steps,
                checks: r.selection.checks + r.projection.checks,
            }),
            Event::Refused {
                source,
                selection,
                factor_wide,
                ..
            } => Some(Purchase {
                probe: selection.probe,
                factor_wide: *factor_wide,
                source,
                value: None,
                steps: selection.certificate.steps,
                checks: selection.certificate.checks,
            }),
            _ => None,
        })
    }

    pub(crate) fn reviews(&self) -> impl Iterator<Item = (&Experiment, &Sample, bool)> {
        self.log.events.iter().filter_map(|event| match event {
            Event::Review {
                test,
                sample,
                accepted,
                ..
            } => Some((test, sample, *accepted)),
            _ => None,
        })
    }

    fn reading(&self, index: usize) -> &Round {
        let Event::Acquire(r) = &self.log.events[index] else {
            unreachable!()
        };
        r
    }

    fn parents(&self, f: usize) -> Option<Vec<usize>> {
        self.log
            .study
            .grafts
            .iter()
            .filter(|g| g.child == f)
            .map(|g| {
                let s = &self.state[g.parent];
                s.review.filter(|_| s.live == [g.model])
            })
            .collect()
    }

    /// Withdraw dependent versions, preserving all independent observations.
    fn invalidate(&mut self, f: usize) -> Vec<usize> {
        let mut affected = Vec::new();
        if let Some(review) = self.state[f].review.take() {
            affected.push(review);
            for i in f + 1..self.state.len() {
                if self.parents(i).is_none() && !self.state[i].readings.is_empty() {
                    let state = std::mem::replace(
                        &mut self.state[i],
                        State::initial(&self.log.study.factors[i]),
                    );
                    affected.extend(state.readings);
                    affected.extend(state.review);
                }
            }
        }
        affected
    }

    fn project(
        &self,
        f: usize,
        readings: &[usize],
        new: Option<(usize, &Sample)>,
    ) -> Result<(Vec<usize>, Certificate), String> {
        // Quotient by predicted outcomes, never by the observed label.
        // On append the prior proof already covers the other observations.
        // Withdrawal must instead rebuild from the original domain.
        let study = &self.log.study;
        let mut inputs = vec![];
        let domain: Vec<usize> = if let Some((probe, sample)) = new {
            inputs.push((self.log.events.len(), probe, sample));
            self.state[f].live.clone()
        } else {
            for &i in readings {
                let r = self.reading(i);
                inputs.push((i, r.probe, &r.sample));
            }
            (0..study.factors[f].models.len()).collect()
        };
        let mut bins = BTreeMap::<Vec<&str>, Vec<usize>>::new();
        for m in domain {
            let signature = inputs
                .iter()
                .map(|&(_, probe, _)| study.pool[probe].predictions[m].as_str())
                .collect();
            bins.entry(signature).or_default().push(m);
        }
        let classes: Vec<_> = bins.into_iter().collect();
        let p = Problem {
            id: format!("hypotheses-{f}"),
            revision: study.revision,
            parts: vec![Part {
                id: format!("factor-{f}"),
                kind: "prediction-class".into(),
                revision: study.revision,
                scale: 0,
                inputs: BTreeMap::new(),
                options: (0..classes.len())
                    .map(|i| Variant {
                        tool: format!("class_{i}"),
                        value: i.to_string(),
                        cost: 0,
                    })
                    .collect(),
            }],
            observations: inputs
                .iter()
                .enumerate()
                .map(|(k, (i, _, sample))| Observation {
                    id: format!("reading-{i}"),
                    revision: study.revision,
                    standing: Standing::Known,
                    rejects: classes
                        .iter()
                        .enumerate()
                        .filter(|(_, (ys, _))| ys[k] != sample.value)
                        .map(|(bin, _)| (0, bin))
                        .collect(),
                })
                .collect(),
            ..Problem::default()
        };
        let report = Session::default().solve(&p, study.slice)?;
        if self.auditing && !report.verify(&p, study.slice) {
            return Err("invalid hypothesis proof".into());
        }
        let indices = match &report.conclusion {
            Conclusion::Impossible => vec![],
            Conclusion::Certain(value) => classes
                [value.parse::<usize>().map_err(|e| e.to_string())?]
            .1
            .clone(),
            _ => return Err("insufficient projection proof".into()),
        };
        let mut certificate = Certificate::read(&report)?;
        certificate.evidence = json!({"classes":classes,"proof":certificate.evidence});
        Ok((indices, certificate))
    }

    /// Exactly one host call on a certified choice. None means no admissible
    /// acquisition. Unknown or invalid evidence never grants a promotion.
    pub fn step(&mut self, acquire: impl FnOnce(usize) -> Sample) -> Result<Option<usize>, String> {
        self.acquire(None, |i| Ok(acquire(i)))
    }

    /// Opt in per acquisition. Calling step again immediately drops the bias.
    /// Past observations, their budget and the original source pins are kept.
    pub fn step_with_credit(
        &mut self,
        credit: &TransferCredit<'_>,
        acquire: impl FnOnce(usize) -> Sample,
    ) -> Result<Option<usize>, String> {
        credit.check(self)?;
        self.acquire(Some(credit), |i| Ok(acquire(i)))
    }

    /// Purchase a monitored probe. Err(proof) is a paid refusal, never a
    /// code or a contradiction. It retires this exact probe for the study.
    pub fn step_observed(
        &mut self,
        credit: Option<&TransferCredit<'_>>,
        observe: impl FnOnce(usize) -> Result<Sample, String>,
    ) -> Result<Option<usize>, String> {
        if let Some(c) = credit {
            c.check(self)?;
        }
        self.acquire(credit, |i| observe(i).map_err(Refusal::Probe))
    }

    /// The host authenticates the scope against the same paid receipt on
    /// acquisition and on restore. A factor refusal gives no model evidence.
    /// The legacy reserve cannot consume this additional information.
    pub fn step_scoped(
        &mut self,
        credit: Option<&TransferCredit<'_>>,
        observe: impl FnOnce(usize) -> Result<Sample, Refusal>,
    ) -> Result<Option<usize>, String> {
        if let Some(c) = credit {
            c.check(self)?;
            if c.reserve.as_ref().is_none_or(|r| !r.conditional) {
                return Err("scoped transfer requires a conditional reserve".into());
            }
        }
        self.acquire(credit, observe)
    }

    fn acquire(
        &mut self,
        credit: Option<&TransferCredit<'_>>,
        acquire: impl FnOnce(usize) -> Result<Sample, Refusal>,
    ) -> Result<Option<usize>, String> {
        let Some(selection) = self.select(credit)? else {
            return Ok(None);
        };
        self.record_purchase(credit, selection, acquire)
    }

    fn select(
        &mut self,
        credit: Option<&TransferCredit<'_>>,
    ) -> Result<Option<policy::Selection>, String> {
        let slice = self.log.study.slice;
        if self.units == 0 || self.steps < 2 * slice || self.log.events.len() >= 256 {
            return Ok(None);
        }
        if self
            .log
            .transfer
            .as_ref()
            .is_some_and(|m| m.reserve.is_some())
            && credit.is_none_or(|c| c.reserve.is_none())
        {
            return Err("cannot drop an active reserve".into());
        }
        let Some(choice) = self.proposals(credit)? else {
            return Ok(None);
        };
        if let Some(c) = credit {
            c.record(self);
        }
        self.steps -= 2 * slice;
        let selection = match choice.solve(slice, self.auditing) {
            Ok(result) => result,
            Err(reason) => {
                self.log.events.push(Event::Failed {
                    factor_wide: false,
                    refusal: None,
                    reading: None,
                    cost: 0,
                    selection: None,
                    reason: reason.clone(),
                });
                return Err(reason);
            }
        };
        Ok(Some(selection))
    }

    fn record_purchase(
        &mut self,
        credit: Option<&TransferCredit<'_>>,
        selection: policy::Selection,
        acquire: impl FnOnce(usize) -> Result<Sample, Refusal>,
    ) -> Result<Option<usize>, String> {
        let probe = selection.probe;
        let p = &self.log.study.pool[probe];
        let f = p.factor;
        let cost = p.cost;
        self.units -= cost;
        let raw = acquire(probe);
        let factor_wide = matches!(raw, Err(Refusal::Factor(_)));
        let result = raw.map_err(|r| match r {
            Refusal::Probe(s) | Refusal::Factor(s) => s,
        });
        let y = result.as_ref().ok().map(|sample| sample.value.as_str());
        let incompatible = credit
            .and_then(|c| c.reserve.as_ref())
            .is_some_and(|guard| !guard.accepts(self, probe, y, factor_wide));
        let contradictory = factor_wide
            && self
                .purchases()
                .any(|r| r.value.is_some() && self.log.study.pool[r.probe].factor == f);
        let invalid_proof = result.as_ref().is_err_and(|source| {
            !valid(source)
                || self.reserved.contains(source)
                || self.purchases().any(|r| r.source == source)
                || self.log.events.iter().any(|e| match e {
                    Event::Review { sample, .. }
                    | Event::Failed {
                        reading: Some((_, sample)),
                        ..
                    } => sample.source == *source,
                    _ => false,
                })
        });
        if incompatible || contradictory || invalid_proof {
            let reason = if incompatible {
                "paid observation outside reserve contract"
            } else {
                "invalid or contradictory refusal"
            }
            .to_string();
            let (reading, refusal) = match result {
                Ok(mut sample) => {
                    if sample.source.len() > 4096 {
                        sample.source.clear();
                    }
                    if sample.value.len() > 4096 {
                        sample.value.clear();
                    }
                    (Some((probe, sample)), None)
                }
                Err(mut proof) => {
                    if proof.len() > 4096 {
                        proof.clear();
                    }
                    (None, Some(proof))
                }
            };
            self.log.events.push(Event::Failed {
                factor_wide,
                refusal,
                reading,
                cost,
                selection: Some(Box::new(selection)),
                reason: reason.clone(),
            });
            return Err(reason);
        }
        let mut sample = match result {
            Ok(x) => x,
            Err(source) => {
                let index = self.log.events.len();
                self.log.events.push(Event::Refused {
                    factor_wide,
                    source,
                    cost,
                    selection: Box::new(selection),
                });
                return Ok(Some(index));
            }
        };
        // Keep malformed payloads bounded and replayably invalid.
        if sample.source.len() > 4096 {
            sample.source.clear()
        }
        if sample.value.len() > 4096 {
            sample.value.clear()
        }
        let state = &self.state[f];
        let before = state.live.clone();
        let mut depends = state.readings.clone();
        depends.extend(self.parents(f).ok_or("missing graft")?);
        let projected = if self.reserved.contains(&sample.source) {
            Err("donor evidence cannot be reused as a target observation".into())
        } else if self
            .log
            .events
            .iter()
            .any(|e| matches!(e,Event::Review{sample:y,..} if y.source==sample.source))
        {
            Err("reserved review source".into())
        } else if self
            .log
            .events
            .iter()
            .any(|e| matches!(e, Event::Refused { source, .. } if source == &sample.source))
        {
            Err("refused evidence cannot be a reading".into())
        } else if valid(&sample.source) && valid(&sample.value) {
            self.project(f, &state.readings, Some((probe, &sample)))
        } else {
            Err("invalid sample".into())
        };
        let (after, projection) = match projected {
            Ok(x) => x,
            Err(reason) => {
                self.log.events.push(Event::Failed {
                    factor_wide: false,
                    refusal: None,
                    reading: Some((probe, sample)),
                    cost,
                    selection: Some(Box::new(selection)),
                    reason: reason.clone(),
                });
                return Err(reason);
            }
        };
        let reuse = match after.len() {
            1 if self.state[f].review.is_some() => Reuse::Qualified,
            0 => Reuse::Suspend,
            1 => Reuse::NeedsReview,
            _ => Reuse::Explore,
        };
        let refuted = before
            .iter()
            .copied()
            .filter(|i| !after.contains(i))
            .collect();
        let invalidated = if after != before {
            self.invalidate(f)
        } else {
            vec![]
        };
        let index = self.log.events.len();
        self.state[f].live = after.clone();
        self.state[f].readings.push(index);
        self.log.events.push(Event::Acquire(Box::new(Round {
            probe,
            sample,
            cost,
            methods: selection.methods,
            alternatives: selection.alternatives,
            selection: selection.certificate,
            depends,
            before,
            after,
            refuted,
            projection,
            reuse,
            invalidated,
        })));
        Ok(Some(index))
    }

    /// Retire the reading, not the identity. Later, independently obtained
    /// readings on the same component stay available for the new proof.
    pub fn withdraw(&mut self, index: usize, reason: String) -> Result<(), String> {
        if self.steps < self.log.study.slice || !valid(&reason) || self.log.events.len() >= 256 {
            return Err("cannot withdraw".into());
        }
        let f = self
            .state
            .iter()
            .position(|s| s.readings.contains(&index))
            .ok_or("inactive reading")?;
        let mut kept = self.state[f].readings.clone();
        kept.retain(|i| *i != index);
        self.steps -= self.log.study.slice;
        let (live, projection) = match self.project(f, &kept, None) {
            Ok(x) => x,
            Err(e) => {
                self.log.events.push(Event::FailedWithdrawal {
                    index,
                    reason,
                    error: e.clone(),
                });
                return Err(e);
            }
        };
        let affected = self.invalidate(f);
        self.state[f].live = live;
        self.state[f].readings = kept;
        self.log.events.push(Event::Withdraw {
            index,
            reason,
            affected,
            projection,
        });
        Ok(())
    }

    /// External qualification. The host vouches for independence/provenance;
    /// enforce disjoint context and source, and a discriminating observation.
    /// No evidence from a review participates in training.
    pub fn review(&mut self, test: Experiment, sample: Sample) -> Result<bool, String> {
        let study = &self.log.study;
        let f = test.factor;
        if self.log.events.len() >= 256
            || self.reserved.contains(&sample.source)
            || !study.matches(&test)
            || self.suspended(f)
            || !valid(&sample.source)
            || !valid(&sample.value)
            || study.pool.iter().any(|p| p.context == test.context)
            || self.purchases().any(|r| r.source == sample.source)
            || self.log.events.iter().any(
                |e| matches!(e,Event::Failed{reading:Some((_,y)),..} if y.source==sample.source),
            )
            || self
                .log
                .events
                .iter()
                .any(|e| matches!(e,Event::Review{test:t,..} if t.context==test.context))
            || self.state[f].live.len() != 1
        {
            return Err(
                "requires external evidence on a fresh context and a single candidate".into(),
            );
        }
        let depends = self.state[f].readings.clone();
        let winner = self.state[f].live[0];
        // An independent counterexample cannot be outvoted by cherry-picking
        // another test. A contradicted model needs a new catalogue revision.
        let contradicted = self.log.events.iter().any(|e| {
            matches!(e,Event::Review{test:t,sample:y,..}
            if t.factor==f && t.predictions[winner]!=y.value)
        });
        let accepted = !contradicted
            && test.predictions[winner] == sample.value
            && test
                .predictions
                .iter()
                .filter(|y| **y == sample.value)
                .count()
                == 1;
        let affected = if test.predictions[winner] != sample.value || accepted {
            self.invalidate(f)
        } else {
            vec![]
        };
        if accepted {
            self.state[f].review = Some(self.log.events.len());
        }
        self.log.events.push(Event::Review {
            test,
            sample,
            depends,
            accepted,
            affected,
        });
        Ok(accepted)
    }

    pub fn revoke(&mut self, factor: usize, reason: String) -> Result<(), String> {
        if self.qualified(factor).is_none() || !valid(&reason) || self.log.events.len() >= 256 {
            return Err("no live approval or missing reason".into());
        }
        let affected = self.invalidate(factor);
        self.log.events.push(Event::Revoke {
            factor,
            reason,
            affected,
        });
        Ok(())
    }

    pub fn checkpoint(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(&self.log).map_err(|e| e.to_string())
    }

    /// Offline audit, not a way to replenish a running campaign's budget.
    pub fn restore(study: Study, data: &[u8]) -> Result<Self, String> {
        Self::replay(study, data, None)
    }

    /// Supply the independently reconstructed credit, never weights from disk.
    pub fn restore_with_credit(
        study: Study,
        data: &[u8],
        credit: &TransferCredit<'_>,
    ) -> Result<Self, String> {
        Self::replay(study, data, Some(credit))
    }

    fn replay(
        study: Study,
        data: &[u8],
        credit: Option<&TransferCredit<'_>>,
    ) -> Result<Self, String> {
        let log: Log = serde_json::from_slice(data).map_err(|e| e.to_string())?;
        if !matches!(
            (log.schema, log.transfer.is_some(), credit.is_some()),
            (1, false, false) | (2, true, true)
        ) || log.study != study
            || log.events.len() > 256
            || log.transfer.as_ref().is_some_and(|m| {
                m.steps.is_empty()
                    || m.steps.len() > log.events.len()
                    || credit.is_none_or(|c| !c.matches(&m.sources))
            })
        {
            return Err("foreign research log".into());
        }
        let mut next = Self::new(study)?;
        next.auditing = true;
        for (index, event) in log.events.into_iter().enumerate() {
            let applied = credit.filter(|_| {
                log.transfer
                    .as_ref()
                    .is_some_and(|m| m.steps.contains(&index))
            });
            if let Some(c) = applied {
                c.check(&next)?;
            }
            match &event {
                Event::Acquire(r) => {
                    next.acquire(applied, |_| Ok(r.sample.clone()))?;
                }
                Event::Refused {
                    source,
                    factor_wide,
                    ..
                } => {
                    let refusal = if *factor_wide {
                        Refusal::Factor(source.clone())
                    } else {
                        Refusal::Probe(source.clone())
                    };
                    next.acquire(applied, |_| Err(refusal))?;
                }
                Event::Failed {
                    reading,
                    refusal,
                    factor_wide,
                    ..
                } => {
                    let _ = next.acquire(applied, |_| {
                        if let Some(proof) = refusal {
                            return Err(if *factor_wide {
                                Refusal::Factor(proof.clone())
                            } else {
                                Refusal::Probe(proof.clone())
                            });
                        }
                        Ok({
                            reading.as_ref().map(|(_, x)| x.clone()).unwrap_or(Sample {
                                source: String::new(),
                                value: String::new(),
                            })
                        })
                    });
                }
                Event::FailedWithdrawal { index, reason, .. } => {
                    let _ = next.withdraw(*index, reason.clone());
                }
                Event::Withdraw { index, reason, .. } => next.withdraw(*index, reason.clone())?,
                Event::Review { test, sample, .. } => {
                    next.review(test.clone(), sample.clone())?;
                }
                Event::Revoke { factor, reason, .. } => next.revoke(*factor, reason.clone())?,
            }
            if next.log.events.get(index) != Some(&event) {
                return Err("research replay mismatch".into());
            }
        }
        if next.log.transfer != log.transfer {
            return Err("research credit manifest mismatch".into());
        }
        next.auditing = false;
        Ok(next)
    }
}

pub use policy::Method;

#[cfg(test)]
mod tests;
