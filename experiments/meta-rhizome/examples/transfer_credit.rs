//! External evaluator frozen in TRANSFER_PROTOCOL.md. No oracle in Study.
use serde_json::{Value, json};
use this_inert_generator::descent::research::{
    Experiment, Factor, Journal, Policy, Sample, Scope, Study, TransferCredit,
};

const PRESSURES: [usize; 8] = [0, 0, 1, 1, 1, 2, 3, 4];
const MAIN: [usize; 9] = [0, 0, 0, 1, 1, 1, 2, 3, 4];
const ORDERS: [[usize; 4]; 2] = [[1, 2, 3, 4], [4, 3, 2, 1]];
const SLICE: u64 = 1_000_000;

fn study(id: &str, cuts: [usize; 4], policy: Policy, source: bool) -> Study {
    let units = if source { 3 } else { 2 };
    let pool = cuts
        .map(|k| Experiment {
            factor: 0,
            context: format!("{id}/cut/{k}"),
            predictions: (0..5)
                .map(|i| {
                    if source {
                        if i < k { "open" } else { "closed" }.to_owned()
                    } else {
                        u8::from(i < k).to_string()
                    }
                })
                .collect(),
            cost: 1,
        })
        .to_vec();
    Study {
        objective: id.into(),
        revision: 1,
        policy,
        units,
        steps: u64::from(units) * 2 * SLICE,
        slice: SLICE,
        lambda: 1,
        grafts: vec![],
        pool,
        factors: vec![Factor {
            id: if source { "pressure" } else { "defect" }.into(),
            scope: Scope::Parameter,
            models: (0..5).map(|i| format!("slot{i}")).collect(),
        }],
    }
}

fn control(id: &str, predictions: Vec<String>, observed: usize) -> (Experiment, Sample) {
    (
        Experiment {
            factor: 0,
            context: format!("{id}/reserved"),
            predictions,
            cost: 1,
        },
        Sample {
            source: format!("independent/{id}"),
            value: observed.to_string(),
        },
    )
}

fn replay(s: Study, j: &Journal, c: Option<&TransferCredit<'_>>) -> Result<Journal, String> {
    let bytes = j.checkpoint()?;
    let restored = match c {
        Some(credit) => Journal::restore_with_credit(s, &bytes, credit)?,
        None => Journal::restore(s, &bytes)?,
    };
    assert_eq!(restored.remaining(), j.remaining());
    assert_eq!(restored.checkpoint()?, bytes);
    Ok(restored)
}

#[derive(Default)]
struct Metrics {
    units: u32,
    steps: u64,
    checks: u64,
    valid: u32,
    errors: u32,
    abstain: u32,
}

impl Metrics {
    fn record(&mut self, j: &Journal, cuts: [usize; 4]) -> Value {
        let mut probes = vec![];
        for (_, r) in j.rounds() {
            self.units += r.cost;
            self.steps += r.selection.steps + r.projection.steps;
            self.checks += r.selection.checks + r.projection.checks;
            probes.push(json!([
                cuts[r.probe],
                r.methods,
                r.before.len(),
                r.after.len()
            ]));
        }
        let Some([_]) = j.live(0) else {
            self.abstain += 1;
            return json!([probes, "abstain"]);
        };
        if j.qualified(0).is_some() {
            self.valid += 1;
            json!([probes, "qualified"])
        } else {
            self.errors += 1;
            json!([probes, "wrong"])
        }
    }

    fn result(&self) -> Value {
        json!({"units":self.units,"steps":self.steps,"checks":self.checks,
            "discoveries":self.valid,"errors":self.errors,"abstain":self.abstain,
            "units_per_discovery":(self.valid>0).then_some([self.units,self.valid])})
    }
}

fn donor(index: usize, level: usize) -> Result<Journal, String> {
    let cuts = ORDERS[index % 2];
    let id = format!("valve-{index}");
    let s = study(&id, cuts, Policy::Adaptive, true);
    let mut j = Journal::new(s.clone())?;
    let threshold = 5 + level * 10;
    while j.live(0).unwrap().len() > 1 {
        j.step(|i| Sample {
            source: format!("{id}/switch/{}", cuts[i]),
            value: if threshold < 10 * cuts[i] {
                "open"
            } else {
                "closed"
            }
            .into(),
        })?
        .ok_or("unfinished donor")?;
    }
    let (test, sample) = control(
        &id,
        (0..5).map(|i| (5_000 + 10_000 * i).to_string()).collect(),
        threshold * 1000,
    );
    assert!(j.review(test, sample)?);
    replay(s, &j, None)
}
fn lot(
    s: Study,
    cuts: [usize; 4],
    mask: [u32; 5],
    credit: Option<&TransferCredit<'_>>,
) -> Result<Journal, String> {
    let mut j = Journal::new(s.clone())?;
    for turn in 0..2 {
        let acquire = |i: usize| Sample {
            source: format!("{}/group/{}", s.objective, cuts[i]),
            value: mask[..cuts[i]].iter().sum::<u32>().to_string(),
        };
        match credit {
            Some(c) => j.step_with_credit(c, acquire)?,
            None => j.step(acquire)?,
        }
        .ok_or("incomplete trial")?;
        if turn == 0 {
            j = replay(s.clone(), &j, credit)?;
        }
    }
    assert_eq!(j.remaining(), (0, 0));
    // The control is evaluated for all arms. Only a singleton can be reviewed.
    let weighted = mask
        .iter()
        .zip([1, 2, 4, 8, 16])
        .map(|(m, w)| m * w)
        .sum::<u32>();
    let (test, sample) = control(
        &s.objective,
        (0..5).map(|i| (1 << i).to_string()).collect(),
        weighted as usize,
    );
    let prediction = j.predict(&test);
    if let Some([model]) = j.live(0) {
        let correct = mask[*model] == 1;
        assert_eq!(prediction == Some(sample.value.as_str()), correct);
        assert_eq!(j.review(test, sample)?, correct);
    } else {
        assert_eq!(prediction, None);
    }
    replay(s, &j, credit)
}

fn main() -> Result<(), String> {
    let mut history = Metrics::default();
    let mut trials = vec![];
    let mut donors = vec![];
    for (i, p) in PRESSURES.into_iter().enumerate() {
        let j = donor(i, p)?;
        trials.push(history.record(&j, ORDERS[i % 2]));
        donors.push(j);
    }
    let frozen = donors
        .iter()
        .map(Journal::checkpoint)
        .collect::<Result<Vec<_>, _>>()?;
    let credit = TransferCredit::from_qualified(&donors.iter().collect::<Vec<_>>())?;
    println!(
        "{}",
        json!({"series":"sources","metrics":history.result(),"traces":trials})
    );
    let drift = MAIN.map(|x| 4 - x);
    for (series, positions) in [
        ("main", MAIN.as_slice()),
        ("balanced", &[0, 1, 2, 3, 4]),
        ("drift", &drift),
    ] {
        for (arm, policy, bias) in [
            ("fixed", Policy::Fixed, None),
            ("adaptive", Policy::Adaptive, None),
            ("transfer", Policy::Adaptive, Some(&credit)),
        ] {
            let mut metrics = Metrics::default();
            let mut trials = vec![];
            for (i, &p) in positions.iter().enumerate() {
                let mask = std::array::from_fn(|j| u32::from(j == p));
                for (o, cuts) in ORDERS.into_iter().enumerate() {
                    let id = format!("lot-{series}-{i}-{o}");
                    let j = lot(study(&id, cuts, policy, false), cuts, mask, bias)?;
                    trials.push(metrics.record(&j, cuts));
                }
            }
            println!(
                "{}",
                json!({"series":series,"arm":arm,"metrics":metrics.result(),"traces":trials})
            );
        }
    }
    for (i, j) in donors.iter().enumerate() {
        assert_eq!(j.checkpoint()?, frozen[i]);
        assert!(j.qualified(0).is_some());
    }
    Ok(())
}
