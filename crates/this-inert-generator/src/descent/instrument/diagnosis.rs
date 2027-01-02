mod group;
mod revision;
use super::*;
use crate::descent::research::{Experiment, Factor, Journal, Policy, Sample, Scope, Study};
pub use group::audit_group;

/// Signature of the *observed code* per rival, not a claim about a hidden
/// physical quantity. Estimated codes only support conditional diagnoses.
#[derive(Clone, Debug, Serialize)]
pub struct Test {
    pub request: Request,
    pub predictions: Vec<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Inquiry {
    pub objective: Key,
    pub causes: Vec<String>,
    pub tests: Vec<Test>,
    pub policy: Policy,
    pub lambda: u32,
    pub units: u32,
    pub steps: u64,
    pub slice: u64,
}

pub(super) struct Trace {
    origin: Origin,
    study: Study,
    tests: Vec<Test>,
    targets: Vec<Origin>,
    forecasts: Vec<Forecast>,
    group: Option<group::Group>,
    revision: Option<revision::Revision>,
    blocked: Vec<(Key, String)>,
    support: Vec<usize>,
    journal: Journal,
    failure: Option<String>,
}

#[derive(Serialize, serde::Deserialize)]
struct Forecast {
    origin: Origin,
    request: Request,
    experiment: Experiment,
    prediction: Option<i64>,
    receipt: Option<usize>,
    accepted: Option<bool>,
    review_index: Option<usize>,
    counterexample: bool,
}

impl Monitor {
    /// An admitted sensor is one Journal experiment. All selection, costs,
    /// compositional alternatives and projection proofs are native to #728.
    pub fn diagnose(&mut self, object: &Key, ask: Inquiry) -> Result<usize, String> {
        if ask.tests.len() > 32 {
            return Err("oversized inquiry".into());
        }
        self.diagnose_series(&vec![object.clone(); ask.tests.len()], ask)
    }

    /// One target per experiment. The journal selects an instrument AND its
    /// capture. Repeated instruments on different captures have distinct contexts.
    pub fn diagnose_series(&mut self, objects: &[Key], ask: Inquiry) -> Result<usize, String> {
        if objects.len() != ask.tests.len() || !key(&ask.objective) || ask.tests.len() > 32 {
            return Err("invalid inquiry or target count".into());
        }
        let mut tests = vec![];
        let mut targets = vec![];
        let mut blocked = vec![];
        let mut pool = vec![];
        for (object, test) in objects.iter().zip(ask.tests) {
            let c = self.objects.get(&object.id).ok_or("missing capture")?;
            if &c.origin.stamp.object != object {
                return Err("stale target".into());
            }
            let origin = &c.origin;
            let q = &test.request;
            if let Err(e) = self.admit(c, q) {
                blocked.push((q.instrument.clone(), e));
                continue;
            }
            if tests
                .iter()
                .zip(&targets)
                .any(|(t, o): (&Test, &Origin)| o == origin && t.request == *q)
            {
                return Err("duplicate measurement in inquiry".into());
            }
            let spec = &self.bindings[&q.instrument].spec;
            pool.push(Experiment {
                factor: 0,
                context: crate::digest(&(&origin, spec, q)),
                predictions: test.predictions.iter().map(|x| x.to_string()).collect(),
                cost: spec.cost,
            });
            targets.push(origin.clone());
            tests.push(test);
        }
        if pool.is_empty() {
            return Err("no accessible observation".into());
        }
        let study = Study {
            objective: ask.objective.id,
            revision: ask.objective.version,
            factors: vec![Factor {
                id: "cause".into(),
                scope: Scope::Unknown,
                models: ask.causes,
            }],
            pool,
            grafts: vec![],
            policy: ask.policy,
            lambda: ask.lambda,
            units: ask.units.min(self.units),
            steps: ask.steps.min(self.steps),
            slice: ask.slice,
        };
        let mut journal = Journal::new(study.clone())?;
        let mut support = vec![];
        let mut failure = None;
        while journal.live(0).is_some_and(|v| v.len() > 1) {
            let result = journal.step(|i| {
                // No label, reference or threshold is available to selection.
                let id = self
                    .observe(&targets[i].stamp.object, tests[i].request.clone())
                    .expect("immutable capture");
                support.push(id);
                if self.invalid.contains_key(&id) {
                    return Sample {
                        source: self.receipts[id].proof.clone(),
                        value: String::new(),
                    };
                }
                let r = &self.receipts[id];
                Sample {
                    source: r.proof.clone(),
                    value: r
                        .reading
                        .as_ref()
                        .map(|v| v.value.to_string())
                        .unwrap_or_default(),
                }
            });
            match result {
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(reason) => {
                    failure = Some(reason);
                    break;
                }
            }
        }
        // Sensor units have already been debited by observe. Burn exactly
        // the search slices reserved by Journal, including failed steps.
        self.steps -= study.steps - journal.remaining().1;
        let id = self.diagnoses.len();
        let origin = support
            .first()
            .map_or_else(|| targets[0].clone(), |&i| self.receipts[i].origin.clone());
        self.diagnoses.push(Trace {
            origin,
            targets,
            forecasts: vec![],
            group: None,
            revision: None,
            study,
            tests,
            blocked,
            support,
            journal,
            failure,
        });
        Ok(id)
    }

    fn stale(&self, t: &Trace) -> bool {
        self.origin(&t.origin.stamp.object.id) != Some(&t.origin)
            || t.support
                .iter()
                .chain(t.revision.iter().flat_map(|x| &x.support))
                .chain(t.forecasts.iter().filter_map(|f| f.receipt.as_ref()))
                .any(|id| self.invalid.contains_key(id))
    }

    /// The caller can replay the archived proof without rerunning selection
    /// on invented samples. A stale trace remains readable only as history.
    pub fn journal(&self, id: usize) -> Result<&Journal, String> {
        let t = self.diagnoses.get(id).ok_or("unknown inquiry")?;
        if self.stale(t) || t.failure.is_some() || t.forecasts.iter().any(|f| f.counterexample) {
            return Err("withdrawn or incomplete evidence".into());
        }
        Ok(&t.journal)
    }

    /// Audit outside the acquisition loop. Bind each native sample to the
    /// exact receipt whose operator can be checked with Monitor::verify.
    pub fn replay(&self, id: usize) -> Result<Journal, String> {
        let j = self.journal(id)?;
        let t = &self.diagnoses[id];
        if let Some(revision) = &t.revision {
            if self.infer(revision.source)? != *revision {
                return Err("unbound revision".into());
            }
        }
        let restored = Journal::restore(t.study.clone(), &j.checkpoint()?)?;
        if restored.rounds().count() != t.support.len() {
            return Err("missing support".into());
        }
        for ((_, round), &rid) in restored.rounds().zip(&t.support) {
            let r = &self.receipts[rid];
            if r.origin != t.targets[round.probe]
                || t.tests[round.probe].request != r.request
                || r.cost != round.cost
                || r.proof != round.sample.source
                || r.reading
                    .as_ref()
                    .map(|raw| raw.value.to_string())
                    .ok()
                    .as_ref()
                    != Some(&round.sample.value)
            {
                return Err("unbound journal evidence".into());
            }
        }
        let mut reviews = restored.reviews();
        let mut forecasts: Vec<_> = t.forecasts.iter().collect();
        forecasts.sort_by_key(|f| f.review_index);
        for f in forecasts {
            if let Some(i) = f.receipt {
                let r = &self.receipts[i];
                if r.origin != f.origin || r.request != f.request {
                    return Err("unbound external observation".into());
                }
                if let Some(accepted) = f.accepted {
                    let (test, sample, ok) = reviews.next().ok_or("missing review")?;
                    let raw = r.reading.as_ref().map_err(|_| "refused review")?;
                    if test != &f.experiment
                        || ok != accepted
                        || sample.source != r.proof
                        || sample.value != raw.value.to_string()
                    {
                        return Err("unbound review evidence".into());
                    }
                }
            }
        }
        self.replay_group(t, &mut reviews)?;
        if reviews.next().is_some() {
            return Err("orphan review".into());
        }
        drop(reviews);
        Ok(restored)
    }

    /// Commit the mechanism predictions on a fresh context before any
    /// measurement of it. The host supplies predictions, never an oracle label.
    pub fn forecast(
        &mut self,
        id: usize,
        object: &Key,
        mut test: Test,
    ) -> Result<Option<i64>, String> {
        let journal = self.journal(id)?;
        let t = &self.diagnoses[id];
        let c = self.objects.get(&object.id).ok_or("missing target")?;
        if let Some(revision) = &t.revision {
            if self.has_history(&c.origin) {
                return Err("already observed in discovery".into());
            }
            revision.expand(&mut test)?;
        }
        if t.group.is_some()
            || &c.origin.stamp.object != object
            || t.targets
                .iter()
                .any(|o| o.stamp.object.id == object.id || o.digest == c.origin.digest)
            || t.forecasts.iter().any(|f| {
                f.origin.stamp.object.id == object.id || f.origin.digest == c.origin.digest
            })
            || self.receipts.iter().any(|r| r.origin == c.origin)
            || test.predictions.len() != t.study.factors[0].models.len()
            || !t.tests.iter().any(|p| p.request == test.request)
            || t.forecasts.len() >= 32
            || t.forecasts.iter().any(|f| f.receipt.is_some())
        {
            return Err("requires a fresh holdout and a matching probe before review".into());
        }
        self.admit(c, &test.request)?;
        let spec = &self.bindings[&test.request.instrument].spec;
        let experiment = Experiment {
            factor: 0,
            context: crate::digest(&(&c.origin, spec, &test.request)),
            predictions: test.predictions.iter().map(ToString::to_string).collect(),
            cost: spec.cost,
        };
        let prediction = journal.predict(&experiment).and_then(|v| v.parse().ok());
        self.diagnoses[id].forecasts.push(Forecast {
            origin: c.origin.clone(),
            request: test.request,
            experiment,
            prediction,
            receipt: None,
            accepted: None,
            review_index: None,
            counterexample: false,
        });
        Ok(prediction)
    }

    /// Consume the already paid receipt, never reacquire it. Require a live
    /// exact measurement corroborated by a point reference from the host.
    /// A consensus that has multiple explanations cannot promote a model.
    pub fn review_receipt(&mut self, id: usize, receipt: usize) -> Result<Option<bool>, String> {
        self.journal(id)?;
        let r = self.receipts.get(receipt).ok_or("absent receipt")?;
        let t = &self.diagnoses[id];
        if t.group.is_some() || t.revision.is_some() {
            return Err("group or revised model requires joint review".into());
        }
        let raw = self.exact_review(t, receipt)?;
        let t = &mut self.diagnoses[id];
        let review_index = t.journal.reviews().count();
        let f = t
            .forecasts
            .iter_mut()
            .find(|f| f.origin == r.origin && f.request == r.request && f.receipt.is_none())
            .ok_or("missing precommitted forecast")?;
        let accepted = if t.journal.live(0).is_some_and(|v| v.len() == 1) {
            Some(t.journal.review(
                f.experiment.clone(),
                Sample {
                    source: r.proof.clone(),
                    value: raw.to_string(),
                },
            )?)
        } else {
            None
        };
        f.accepted = accepted;
        f.review_index = accepted.map(|_| review_index);
        f.receipt = Some(receipt);
        f.counterexample = f.prediction.is_some_and(|p| p != raw);
        Ok(accepted)
    }

    fn exact_review(&self, t: &Trace, receipt: usize) -> Result<i64, String> {
        let r = self.receipts.get(receipt).ok_or("absent receipt")?;
        let raw = r.reading.as_ref().map_err(|_| "refused observation")?;
        if self.status(receipt) != Status::Measured
            || raw.uncertainty != 0
            || !self
                .challenges
                .iter()
                .any(|c| c.receipt == receipt && c.agrees && c.reference.interval == [raw.value; 2])
        {
            return Err("unverified review".into());
        }

        if t.support.iter().any(|&i| {
            !matches!(
                &self.receipts[i].reading,
                Ok(Raw {
                    kind: Kind::Measured,
                    uncertainty: 0,
                    ..
                })
            )
        }) {
            return Err("indirect or uncertain training evidence".into());
        }
        Ok(raw.value)
    }

    /// Conditional conclusions and untried discriminators, not an absolute
    /// claim of causality. An invalid trace exposes no live winner.
    pub fn explain(&self, id: usize) -> Option<Value> {
        let t = self.diagnoses.get(id)?;
        let live = t.journal.live(0)?;
        let stale = self.stale(t);
        let counterexample = t.forecasts.iter().any(|f| f.counterexample);
        let active = !stale && t.failure.is_none() && !counterexample;
        let status = if stale {
            "Invalidated"
        } else if t.failure.is_some() {
            "Refused"
        } else if t.support.is_empty() {
            "Unknown"
        } else if live.is_empty() || counterexample {
            "Contradiction"
        } else if live.len() > 1 {
            "Ambiguous"
        } else if t
            .support
            .iter()
            .any(|&i| self.status(i) == Status::Estimated)
        {
            "Estimated"
        } else {
            "Conditional"
        };
        let models = &t.study.factors[0].models;
        let mut blocked = t.blocked.clone();
        let mut missing = vec![];
        let mut splits = vec![];
        let mut outcomes = vec![];
        let mut spent = 0;
        let mut checks = 0;
        let mut used = BTreeSet::new();
        for ((_, r), &rid) in t.journal.rounds().zip(&t.support) {
            used.insert(r.probe);
            spent += r.selection.steps + r.projection.steps;
            checks += r.selection.checks + r.projection.checks;
            let ids: Vec<_> = r.refuted.iter().map(|&i| &models[i]).collect();
            outcomes.push(
                json!({"receipt":rid,"selected":t.tests[r.probe].request,"excluded":ids,
                "methods":r.methods,"bound":r.selection.plan["bound"],"cost":r.cost}),
            );
        }
        if active {
            for (i, p) in t
                .tests
                .iter()
                .enumerate()
                .filter(|(i, _)| !used.contains(i))
            {
                let k = &p.request.instrument;
                let target = &t.targets[i];
                let c = &self.objects[&target.stamp.object.id];
                if &c.origin != target {
                    blocked.push((k.clone(), "superseded capture".into()));
                    continue;
                }
                if let Err(reason) = self.admit(c, &p.request) {
                    blocked.push((k.clone(), reason));
                    continue;
                }
                missing.push(&k.id);
                let bins: BTreeSet<_> = live.iter().map(|&h| p.predictions[h]).collect();
                if bins.len() > 1 {
                    splits.push(
                        json!({"target":target.stamp.object,"request":p.request,"outcomes":bins,"cost":t.study.pool[i].cost,
                        "affordable":t.journal.remaining().0.min(self.units)>=t.study.pool[i].cost
                            && t.journal.remaining().1.min(self.steps)>=2*t.study.slice}),
                    );
                }
            }
        }
        let remaining: Vec<_> = live
            .iter()
            .filter(|_| active)
            .map(|&i| &models[i])
            .collect();
        let mut result = json!({"id":id,"object":t.origin.stamp.object.id,"origin":t.origin,"status":status,
            "remaining":remaining,"missing":missing,"unavailable":blocked,"discriminators":splits,
            "support":t.support,"targets":t.targets,"forecasts":t.forecasts,
            "qualified":active && t.journal.qualified(0).is_some(),"history":outcomes,"failure":t.failure,"steps":t.failure.is_none().then_some(spent),"checks":t.failure.is_none().then_some(checks),
            "reserved_steps":t.study.steps-t.journal.remaining().1,"debited_units":t.study.units-t.journal.remaining().0,
            "remaining_budget":t.journal.remaining(),"objective":t.study.objective,
            "journal":serde_json::from_slice::<Value>(&t.journal.checkpoint().ok()?).ok()?});
        if let Some(group) = &t.group {
            result["group"] = json!(group);
        }
        if let Some(revision) = &t.revision {
            result["revision"] = json!(revision);
        }
        Some(result)
    }
}
