use super::*;
use crate::descent::research::{Experiment, Factor, Journal, Policy, Sample, Scope, Study};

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
    blocked: Vec<(Key, String)>,
    support: Vec<usize>,
    journal: Journal,
    failure: Option<String>,
}

impl Monitor {
    /// An admitted sensor is one Journal experiment. All selection, costs,
    /// compositional alternatives and projection proofs are native to #728.
    pub fn diagnose(&mut self, object: &Key, ask: Inquiry) -> Result<usize, String> {
        let c = self.objects.get(&object.id).ok_or("missing capture")?;
        if &c.origin.stamp.object != object || !key(&ask.objective) || ask.tests.len() > 32 {
            return Err("invalid inquiry or stale object".into());
        }
        let origin = c.origin.clone();
        let mut tests = vec![];
        let mut blocked = vec![];
        let mut pool = vec![];
        for test in ask.tests {
            let q = &test.request;
            if let Err(e) = self.admit(c, q) {
                blocked.push((q.instrument.clone(), e));
                continue;
            }
            if tests.iter().any(|t: &Test| t.request == *q) {
                return Err("duplicate measurement in inquiry".into());
            }
            let spec = &self.bindings[&q.instrument].spec;
            pool.push(Experiment {
                factor: 0,
                context: crate::digest(&(&origin, spec, q)),
                predictions: test.predictions.iter().map(|x| x.to_string()).collect(),
                cost: spec.cost,
            });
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
                    .observe(object, tests[i].request.clone())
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
        self.diagnoses.push(Trace {
            origin,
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
            || t.support.iter().any(|id| self.invalid.contains_key(id))
    }

    /// The caller can replay the archived proof without rerunning selection
    /// on invented samples. A stale trace remains readable only as history.
    pub fn journal(&self, id: usize) -> Result<&Journal, String> {
        let t = self.diagnoses.get(id).ok_or("unknown inquiry")?;
        if self.stale(t) || t.failure.is_some() {
            return Err("withdrawn or incomplete evidence".into());
        }
        Ok(&t.journal)
    }

    /// Audit outside the acquisition loop. Bind each native sample to the
    /// exact receipt whose operator can be checked with Monitor::verify.
    pub fn replay(&self, id: usize) -> Result<Journal, String> {
        let j = self.journal(id)?;
        let t = &self.diagnoses[id];
        let restored = Journal::restore(t.study.clone(), &j.checkpoint()?)?;
        if restored.rounds().count() != t.support.len() {
            return Err("missing support".into());
        }
        for ((_, round), &rid) in restored.rounds().zip(&t.support) {
            let r = &self.receipts[rid];
            if r.origin != t.origin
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
        Ok(restored)
    }

    /// Conditional conclusions and untried discriminators, not an absolute
    /// claim of causality. An invalid trace exposes no live winner.
    pub fn explain(&self, id: usize) -> Option<Value> {
        let t = self.diagnoses.get(id)?;
        let live = t.journal.live(0)?;
        let stale = self.stale(t);
        let status = if stale {
            "Invalidated"
        } else if t.failure.is_some() {
            "Refused"
        } else if t.support.is_empty() {
            "Unknown"
        } else if live.is_empty() {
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
        if !stale && t.failure.is_none() {
            for (i, p) in t
                .tests
                .iter()
                .enumerate()
                .filter(|(i, _)| !used.contains(i))
            {
                let k = &p.request.instrument;
                let c = &self.objects[&t.origin.stamp.object.id];
                if let Err(reason) = self.admit(c, &p.request) {
                    blocked.push((k.clone(), reason));
                    continue;
                }
                missing.push(&k.id);
                let bins: BTreeSet<_> = live.iter().map(|&h| p.predictions[h]).collect();
                if bins.len() > 1 {
                    splits.push(
                        json!({"request":p.request,"outcomes":bins,"cost":t.study.pool[i].cost,
                        "affordable":t.journal.remaining().0.min(self.units)>=t.study.pool[i].cost
                            && t.journal.remaining().1.min(self.steps)>=2*t.study.slice}),
                    );
                }
            }
        }
        let remaining: Vec<_> = live
            .iter()
            .filter(|_| !stale && t.failure.is_none())
            .map(|&i| &models[i])
            .collect();
        Some(
            json!({"id":id,"object":t.origin.stamp.object.id,"origin":t.origin,"status":status,
            "remaining":remaining,"missing":missing,"unavailable":blocked,"discriminators":splits,
            "support":t.support,"history":outcomes,"failure":t.failure,"steps":t.failure.is_none().then_some(spent),"checks":t.failure.is_none().then_some(checks),
            "reserved_steps":t.study.steps-t.journal.remaining().1,"debited_units":t.study.units-t.journal.remaining().0,
            "remaining_budget":t.journal.remaining(),"objective":t.study.objective,
            "journal":serde_json::from_slice::<Value>(&t.journal.checkpoint().ok()?).ok()?}),
        )
    }
}
