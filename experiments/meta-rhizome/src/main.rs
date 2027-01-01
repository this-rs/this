//! Frozen external evaluator. No oracle or reserved input enters Study.
mod dialogue;
mod fluids;
mod revision;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use this_inert_generator::descent::research::{
    Experiment, Factor, Journal, Policy, Sample, Scope, Study,
};
#[cfg(all(test, feature = "obrain"))]
use this_meta_rhizome::obrain;

struct Bench {
    name: String,
    factors: Vec<Factor>,
    train: Vec<Case>,
    held: Vec<Case>,
}
struct Case {
    factor: usize,
    context: String,
    predictions: Vec<String>,
    observed: String,
    source: String,
}
impl Case {
    fn experiment(&self) -> Experiment {
        Experiment {
            factor: self.factor,
            context: self.context.clone(),
            predictions: self.predictions.clone(),
            cost: 1,
        }
    }

    fn sample(&self) -> Sample {
        Sample {
            source: self.source.clone(),
            value: self.observed.clone(),
        }
    }
}
const SLICE: u64 = 1_000_000;
impl Bench {
    fn campaign(&self, policy: Policy, mut seed: u64, units: u32) -> (Study, Vec<usize>) {
        let mut order: Vec<_> = (0..self.train.len()).collect();
        for i in (1..order.len()).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            order.swap(i, (seed % (i + 1) as u64) as usize);
        }
        let study = Study {
            objective: self.name.clone(),
            revision: 1,
            factors: self.factors.clone(),
            pool: order.iter().map(|&i| self.train[i].experiment()).collect(),
            grafts: vec![],
            policy,
            lambda: 1,
            units,
            steps: 2 * SLICE * u64::from(units),
            slice: SLICE,
        };
        (study, order)
    }

    fn evaluate(&self, j: &Journal, order: &[usize]) -> Value {
        let mut correct = 0;
        let mut errors = 0;
        let mut abstain = 0;
        let mut discoveries = 0;
        let mut ambiguity = 0;
        for (f, factor) in self.factors.iter().enumerate() {
            let oracle: Vec<_> = (0..factor.models.len())
                .filter(|&i| {
                    self.train
                        .iter()
                        .chain(&self.held)
                        .filter(|c| c.factor == f)
                        .all(|c| c.predictions[i] == c.observed)
                })
                .collect();
            assert_eq!(oracle.len(), 1);
            let live = j.live(f).unwrap();
            ambiguity += live.len().saturating_sub(1);
            discoveries += usize::from(live == oracle);
            // Independent enumeration from acquired labels only.
            let empirical: Vec<_> = (0..factor.models.len())
                .filter(|&i| {
                    j.rounds()
                        .map(|(_, r)| &self.train[order[r.probe]])
                        .filter(|c| c.factor == f)
                        .all(|c| c.predictions[i] == c.observed)
                })
                .collect();
            assert_eq!(live, empirical);
            for c in self.held.iter().filter(|c| c.factor == f) {
                let predictions: BTreeSet<_> = live.iter().map(|&i| &c.predictions[i]).collect();
                let test = c.experiment();
                let expected =
                    (predictions.len() == 1).then(|| predictions.first().unwrap().as_str());
                assert_eq!(j.predict(&test), expected);
                match predictions.len() {
                    1 if predictions.contains(&c.observed) => correct += 1,
                    1 => errors += 1,
                    _ => abstain += 1,
                }
            }
        }
        let mut touched = BTreeSet::new();
        let mut found = BTreeSet::new();
        let mut losses = 0;
        let mut revisions = 0;
        let mut steps = 0;
        let mut checks = 0;
        let mut units = 0;
        let mut trace = vec![];
        for (_, r) in j.rounds() {
            let index = order[r.probe];
            let f = self.train[index].factor;
            touched.insert(f);
            revisions += usize::from(r.before != r.after);
            if r.before.len() == 1 && r.after != r.before {
                losses += 1
            }
            if r.after.len() == 1 {
                found.insert(f);
            }
            units += r.cost;
            steps += r.selection.steps + r.projection.steps;
            checks += r.selection.checks + r.projection.checks;
            trace.push(json!([index, r.methods, r.before.len(), r.after.len()]));
        }
        json!({"units":units,"discoveries":discoveries,"ambiguity":ambiguity,
            "units_per_discovery":(discoveries!=0).then_some([units as usize,discoveries]),
            "coverage":touched.len(),"correct":correct,"errors":errors,"abstain":abstain,
            "revisions":revisions,"losses":losses,"retained":found.len()-losses,
            "steps":steps,"checks":checks,"trace":trace})
    }

    fn run(&self, policy: Policy, seed: u64, units: u32, full: bool) -> Result<Value, String> {
        let (study, order) = self.campaign(policy, seed, units);
        let mut j = Journal::new(study)?;
        for _ in 0..units {
            j.step(|i| self.train[order[i]].sample())?
                .ok_or("early stop")?;
        }
        assert_eq!(j.remaining(), (0, 0));
        let mut result = self.evaluate(&j, &order);
        result["domain"] = json!(self.name);
        result["seed"] = json!(seed);
        result["policy"] = json!(policy);
        if full {
            result["log"] = serde_json::from_slice(&j.checkpoint()?).map_err(|e| e.to_string())?;
        }
        Ok(result)
    }
}
fn main() -> Result<(), String> {
    if std::env::args().nth(1).as_deref() == Some("--revision") {
        println!("{}", revision::trace()?);
        return Ok(());
    }
    let full = std::env::args().nth(1).as_deref() == Some("--full");
    for (bench, units) in [(fluids::bench(), 7), (dialogue::bench(), 4)] {
        for seed in 1..=8 {
            for policy in [Policy::Adaptive, Policy::Fixed, Policy::InOrder] {
                println!("{}", bench.run(policy, seed, units, full)?);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clarification_changes_the_projection_before_moving() -> Result<(), String> {
        let b = dialogue::bench();
        let (study, order) = b.campaign(Policy::Adaptive, 1, 4);
        let mut j = Journal::new(study)?;
        for _ in 0..4 {
            j.step(|i| b.train[order[i]].sample())?;
        }
        assert_eq!(j.predict(&b.held[4].experiment()), Some("clarify"));
        assert_eq!(j.predict(&b.held[5].experiment()), Some("move/41/-6"));
        Ok(())
    }

    #[test]
    fn replay_both_domains() -> Result<(), String> {
        for (b, units) in [(fluids::bench(), 7), (dialogue::bench(), 4)] {
            let (study, order) = b.campaign(Policy::Adaptive, 1, units);
            let mut j = Journal::new(study.clone())?;
            j.step(|i| b.train[order[i]].sample())?;
            let bytes = j.checkpoint()?;
            drop(j);
            #[cfg(feature = "obrain")]
            let (bytes, mut db) = {
                let mut db = obrain::Archive::temporary()?;
                db.append(0, &bytes)?;
                (db.reopen(1)?, db)
            };
            let mut next = Journal::restore(study.clone(), &bytes)?;
            for _ in 1..units {
                next.step(|i| b.train[order[i]].sample())?;
            }
            let last = next.checkpoint()?;
            #[cfg(feature = "obrain")]
            let last = {
                db.append(1, &last)?;
                let (rev, checked) = db.resume(study.clone())?;
                assert_eq!(rev, 2);
                assert_eq!(checked.checkpoint()?, last);
                db.reopen(2)?
            };
            let resumed = Journal::restore(study, &last)?;
            let uninterrupted = b.run(Policy::Adaptive, 1, units, true)?;
            assert_eq!(
                serde_json::from_slice::<Value>(&last).unwrap(),
                uninterrupted["log"]
            );
            assert_eq!(resumed.remaining(), (0, 0));
        }
        Ok(())
    }
}
