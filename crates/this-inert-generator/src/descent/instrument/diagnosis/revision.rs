//! One bounded grammar expansion, after a demonstrated counterexample only.
use super::*;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
enum Rule {
    Min(usize, usize),
    Max(usize, usize),
}
impl Rule {
    fn apply(&self, codes: &[i64]) -> i64 {
        match *self {
            Self::Min(i, j) => codes[i].min(codes[j]),
            Self::Max(i, j) => codes[i].max(codes[j]),
        }
    }
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub(super) struct Revision {
    pub(super) source: usize,
    pub(super) support: Vec<usize>,
    proofs: Vec<String>,
    operator: Request,
    base: Vec<String>,
    rules: Vec<Rule>,
}
impl Revision {
    pub(super) fn expand(&self, test: &mut Test) -> Result<(), String> {
        if test.request != self.operator || test.predictions.len() != self.base.len() {
            return Err("supply only the original predictions on the same axis".into());
        }
        for rule in &self.rules {
            test.predictions.push(rule.apply(&test.predictions));
        }
        Ok(())
    }
}

impl Monitor {
    // Enumerate only structural constructors, never parameters fitted to outputs.
    // Both operands must be necessary across the independently challenged rows.
    pub(super) fn infer(&self, id: usize) -> Result<Revision, String> {
        let t = self.diagnoses.get(id).ok_or("missing source")?;
        if t.revision.is_some()
            || self.stale(t)
            || t.failure.is_some()
            || !(t.journal.live(0).is_some_and(|v| v.is_empty())
                || t.forecasts.iter().any(|f| f.counterexample))
        {
            return Err("requires a fresh contradicted base family".into());
        }
        let mut observations = vec![];
        let mut support = vec![];
        let operator = &t.tests[0].request;
        for (&rid, (_, r)) in t.support.iter().zip(t.journal.rounds()) {
            let test = &t.tests[r.probe];
            if &test.request != operator {
                return Err("mixed observables".into());
            }
            observations.push((test.predictions.clone(), self.exact_review(t, rid)?));
            support.push(rid);
        }
        for f in &t.forecasts {
            if let Some(rid) = f.receipt {
                if &f.request != operator {
                    return Err("mixed observables".into());
                }
                let codes = f
                    .experiment
                    .predictions
                    .iter()
                    .map(|s| s.parse::<i64>())
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())?;
                observations.push((codes, self.exact_review(t, rid)?));
                support.push(rid);
            }
        }
        let base = &t.study.factors[0].models;
        if (0..base.len()).any(|i| observations.iter().all(|(xs, y)| xs[i] == *y)) {
            return Err("a primitive still explains the evidence".into());
        }
        let mut rules = vec![];
        for i in 0..base.len() {
            for j in i + 1..base.len() {
                for rule in [Rule::Min(i, j), Rule::Max(i, j)] {
                    if observations.iter().all(|(xs, y)| rule.apply(xs) == *y) {
                        rules.push(rule)
                    }
                }
            }
        }
        if rules.is_empty() || rules.len() + base.len() > 32 {
            return Err("no bounded repair within the finite model limit".into());
        }
        Ok(Revision {
            source: id,
            proofs: support
                .iter()
                .map(|&i| self.receipts[i].proof.clone())
                .collect(),
            support,
            operator: operator.clone(),
            base: base.clone(),
            rules,
        })
    }

    /// Propose the envelope of two primitive scalar mechanisms. The host opts
    /// in only for ordered quantities on which min/max are meaningful. Revision
    /// consumes fresh objects, competes with the primitives and inherits no approval.
    pub fn revise_bounds(
        &mut self,
        source: usize,
        objects: &[Key],
        mut tests: Vec<Test>,
        units: u32,
        steps: u64,
    ) -> Result<usize, String> {
        let revision = self.infer(source)?;
        let s = &self.diagnoses[source].study;
        let objective = Key {
            id: s.objective.clone(),
            version: s.revision.checked_add(1).ok_or("revision overflow")?,
        };
        if self
            .diagnoses
            .iter()
            .any(|d| d.study.objective == objective.id && d.study.revision >= objective.version)
        {
            return Err("revision already exists".into());
        }
        let mut causes = revision.base.clone();
        for rule in &revision.rules {
            causes.push(match *rule {
                Rule::Min(i, j) => format!("min-v1({i},{j})"),
                Rule::Max(i, j) => format!("max-v1({i},{j})"),
            });
        }
        if tests.len() > 32 || tests.len() != objects.len() {
            return Err("invalid revision pool".into());
        }
        let mut seen = BTreeSet::new();
        for (object, test) in objects.iter().zip(&mut tests) {
            let c = self.objects.get(&object.id).ok_or("missing object")?;
            if !seen.insert(&c.origin.digest) || self.has_history(&c.origin) {
                return Err("discovery cannot validate itself".into());
            }
            revision.expand(test)?;
        }
        let ask = Inquiry {
            objective,
            causes,
            tests,
            units,
            steps,
            slice: s.slice,
            policy: s.policy,
            lambda: s.lambda,
        };
        let id = self.diagnose_series(objects, ask)?;
        self.diagnoses[id].revision = Some(revision);
        Ok(id)
    }

    pub(super) fn has_history(&self, o: &Origin) -> bool {
        self.receipts
            .iter()
            .any(|r| r.origin.stamp.object.id == o.stamp.object.id || r.origin.digest == o.digest)
    }
}
