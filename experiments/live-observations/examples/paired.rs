//! Frozen supplementary experiment. Only Monitor chooses and reviews probes.
#[path = "../src/inputs.rs"]
pub mod inputs;
use inputs::{Case, Series};
use serde_json::{Value, json};
use std::path::Path;
use this_brain::monitor::key;
use this_inert_generator::descent::{instrument::*, research::Policy};

const SLICE: u64 = 1_000_000;
const CHANNEL: &str = "3d.transferred";

use inputs::{corroborate, request};

fn test(c: &Case) -> Test {
    Test {
        request: request(CHANNEL),
        predictions: c.predictions.clone(),
    }
}

fn train(m: &mut Monitor, s: &Series, policy: Policy) -> Result<usize, String> {
    let prefix = &s.cases[..s.training];
    let objects: Vec<_> = prefix.iter().map(|c| c.object.clone()).collect();
    let id = m.diagnose_series(
        &objects,
        Inquiry {
            objective: key("3d/mechanism"),
            causes: s.models.iter().map(|name| name.to_string()).collect(),
            tests: prefix.iter().map(test).collect(),
            policy,
            lambda: 1,
            units: 3,
            steps: 6 * SLICE,
            slice: SLICE,
        },
    )?;
    let view = m.explain(id).ok_or("no training trace")?;
    for receipt in view["support"].as_array().unwrap() {
        let rid = receipt.as_u64().unwrap() as usize;
        let object = &m.receipt(rid).unwrap().origin.stamp.object;
        let c = prefix.iter().find(|c| &c.object == object).unwrap();
        assert!(corroborate(m, rid, c.oracle["transferred"])?);
    }
    Ok(id)
}

const PRIMARY: &str = include_str!("../captures/paired.jsonl");

// A later producer may change only the observed integer codes. Never let
// replay substitute a different input, identity, clock or reference.
fn validate(source: &str) -> Result<(), String> {
    if source.lines().count() != 16 || PRIMARY.lines().count() != 16 {
        return Err("wrong number of reserved frames".into());
    }
    for (old, new) in PRIMARY.lines().zip(source.lines()) {
        let mut a: Value = serde_json::from_str(old).map_err(|e| e.to_string())?;
        let mut b: Value = serde_json::from_str(new).map_err(|e| e.to_string())?;
        let expected = a.as_object_mut().unwrap().remove("readings").unwrap();
        let actual = b
            .as_object_mut()
            .and_then(|o| o.remove("readings"))
            .ok_or("missing readings")?;
        let fields = expected.as_object().unwrap();
        if a != b
            || !actual.as_object().is_some_and(|r| {
                r.len() == fields.len()
                    && r.iter().all(|(k, v)| fields.contains_key(k) && v.is_i64())
            })
        {
            return Err("foreign capture, oracle or channel".into());
        }
    }
    Ok(())
}

fn fresh(m: &mut Monitor, lot: usize, fault: bool, source: &str) -> Result<Vec<Case>, String> {
    let mut cases = vec![];
    for (i, line) in source.lines().enumerate().skip(4 * lot).take(4) {
        let mut data: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let reference = data.as_object_mut().unwrap().remove("oracle").unwrap();
        let frame: Frame = serde_json::from_value(data).map_err(|e| e.to_string())?;
        assert_eq!(frame.capture, i as u64 + 1);
        assert_eq!(frame.object, format!("3d/reserve-{:02}", i + 1));
        let mut predictions = inputs::uptake(&frame.input);
        if fault {
            // Counterexample control. Leave measurements and reference untouched.
            predictions[4] += 1;
        }
        let object = m.publish_frame("this-3d/porous/v1".into(), frame)?;
        cases.push(Case {
            object,
            predictions,
            oracle: serde_json::from_value(reference).map_err(|e| e.to_string())?,
        });
    }
    assert_eq!(cases.len(), 4);
    Ok(cases)
}

// Check the returned set after the solver's decision. No ranking or feedback.
fn audit_plan(pool: &[Case], live: &[usize], units: u32, plan: &[usize]) {
    let [winner] = live else {
        assert!(plan.is_empty());
        return;
    };
    let isolates = |set: &[usize]| {
        (0..pool[0].predictions.len()).all(|h| {
            h == *winner
                || set.iter().any(|&i| {
                    let p = &pool[i].predictions;
                    p[h] != p[*winner]
                })
        })
    };
    let shortest = (1_u32..(1 << pool.len()))
        .filter(|mask| mask.count_ones() <= units)
        .map(|mask| {
            (0..pool.len())
                .filter(|i| mask & (1 << i) != 0)
                .collect::<Vec<_>>()
        })
        .filter(|set| isolates(set))
        .map(|set| set.len())
        .min();
    assert_eq!(shortest.unwrap_or(0), plan.len());
    assert!(plan.is_empty() || isolates(plan));
    assert!(plan.windows(2).all(|p| p[0] < p[1]));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trial {
    Standard,
    OneUnit,
    Counterexample,
    Withdraw(usize),
}

fn store(m: &Monitor, out: Option<&Path>, file: &str) -> Result<(), String> {
    if let Some(dir) = out {
        let bytes = serde_json::to_vec(&m.view()).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(file), bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn run(
    lot: usize,
    policy: Policy,
    trial: Trial,
    out: Option<&Path>,
    source: &str,
) -> Result<Value, String> {
    let units = if trial == Trial::OneUnit { 1 } else { 2 };
    let mut m = Monitor::new(vec![], 7, 7 * SLICE)?;
    let train_set = inputs::physical(&mut m, false, None)?;
    let id = train(&mut m, &train_set, policy)?;
    let training = m.explain(id).unwrap();
    let pool = fresh(&mut m, lot, trial == Trial::Counterexample, source)?;
    let mut forecasts = Vec::new();
    for c in &pool {
        forecasts.push(m.forecast(id, &c.object, test(c))?);
    }
    let before = m.remaining();
    let plan = m.plan_review(id, units, SLICE)?;
    assert_eq!(before.0, m.remaining().0);
    assert!(before.1 - m.remaining().1 <= SLICE);
    audit_plan(&pool, m.journal(id)?.live(0).unwrap(), units, &plan);

    let mut purchases = vec![None; pool.len()];
    let mut receipts = vec![];
    for &i in &plan {
        let rid = m.observe(&pool[i].object, request(CHANNEL))?;
        purchases[i] = Some(rid);
        receipts.push(rid);
    }
    assert_eq!(before.0 - m.remaining().0, plan.len() as u32);
    let debited = m.remaining();
    let mut supported = true;
    if !plan.is_empty() {
        if matches!(trial, Trial::Withdraw(_)) {
            assert!(m.review_group(id, &receipts).is_err());
        }
        for (&idx, &rid) in plan.iter().zip(&receipts) {
            supported &= corroborate(&mut m, rid, pool[idx].oracle["transferred"])?;
        }
        if matches!(trial, Trial::Withdraw(_)) {
            assert!(m.review_group(id, &receipts[..1]).is_err());
        }
        if supported {
            let accepted = m.review_group(id, &receipts)?;
            assert_eq!(accepted, trial != Trial::Counterexample);
        } else {
            // A disagreement with the independent reference invalidates
            // this receipt. Never pass it to the journal as ground truth.
            assert!(m.review_group(id, &receipts).is_err());
        }
        assert_eq!(debited, m.remaining());
    }
    let review = m.explain(id).unwrap();
    let group = &review["group"];
    let cover = &group["plan"];
    if !plan.is_empty() {
        assert_eq!(cover["selected"], json!(plan));
        assert_eq!(cover["cost"], json!(plan.len()));
        assert_eq!(cover["certificate"]["bound"], cover["cost"]);
        if supported {
            assert_eq!(group["receipts"], json!(receipts));
        } else {
            assert_eq!(group["receipts"], json!([]));
        }
    }
    if trial == Trial::Counterexample {
        assert!(!plan.is_empty());
        assert_eq!(review["qualified"], false);
        assert_eq!(review["status"], "Contradiction");
        assert!(m.replay(id).is_err());
        return Ok(json!({"control":"counterexample","plan":plan,"status":review["status"]}));
    }
    assert_eq!(review["qualified"], supported && !plan.is_empty());
    assert_eq!(m.replay(id)?.checkpoint()?, m.journal(id)?.checkpoint()?);
    if trial == Trial::OneUnit {
        assert!(plan.is_empty());
        assert_eq!(cover["status"], "OverBudget");
        assert_eq!(cover["cost"], 2);
        return Ok(
            json!({"control":"one-unit","minimum":cover["cost"],"plan":plan,"qualified":review["qualified"]}),
        );
    }
    if let Trial::Withdraw(side) = trial {
        assert_eq!(receipts.len(), 2);
        let rid = receipts[side];
        let saved = m.receipt(rid).unwrap().clone();
        let stamp = &saved.origin.stamp;
        m.advance(&stamp.object, stamp.tick + 1)?;
        let after = m.explain(id).unwrap();
        assert_eq!(after["qualified"], false);
        assert_eq!(after["status"], "Invalidated");
        assert!(m.replay(id).is_err() && m.journal(id).is_err());
        assert_eq!(m.receipt(rid), Some(&saved));
        assert_eq!(m.status(rid), Status::Invalidated);
        assert!(m.verify(receipts[1 - side], 1));
        if side == 0 {
            store(&m, out, "withdrawn.json")?;
        }
        return Ok(json!({"control":"expire","receipt":rid,"status":after["status"]}));
    }

    if lot == 0 && policy == Policy::Adaptive {
        store(&m, out, "monitor.json")?;
    }
    // Post-selection audit only. Reuse each selected receipt exactly once.
    let mut outcomes = vec![];
    let mut counts = [0; 3];
    let mut conflicts = 0;
    for (i, c) in pool.iter().enumerate() {
        let rid = match purchases[i] {
            Some(rid) => rid,
            None => {
                let rid = m.observe(&c.object, request(CHANNEL))?;
                corroborate(&mut m, rid, c.oracle["transferred"])?;
                rid
            }
        };
        let observed = m.receipt(rid).unwrap().reading.as_ref().unwrap().value;
        let oracle = c.oracle["transferred"];
        let status = m.status(rid);
        assert_eq!(status == Status::Invalidated, observed != oracle);
        conflicts += usize::from(observed != oracle);
        counts[match forecasts[i] {
            Some(code) if code == observed && code == oracle => 0,
            Some(_) => 1,
            None => 2,
        }] += 1;
        outcomes.push(json!({"object":c.object.id,"receipt":rid,"prediction":forecasts[i],"observed":observed,"oracle":oracle,"status":status,"predictions":c.predictions}));
    }
    assert_eq!(before.0 - m.remaining().0, 4);
    if !supported && lot > 0 {
        store(&m, out, &format!("conflict-{}.json", lot + 1))?;
    }
    Ok(
        json!({"lot":lot+1,"policy":policy,"survivors":training["remaining"],
        "training_receipts":training["support"],"training_units":training["debited_units"],
        "training_steps":training["steps"],"training_checks":training["checks"],
        "plan":plan,"purchased":receipts,"review_receipts":group["receipts"],"review_units":before.0-debited.0,
        "separators":cover["separators"],"plan_status":cover["status"],"bound":cover["certificate"]["bound"],
        "plan_steps":cover["certificate"]["steps"],"plan_checks":cover["certificate"]["checks"],
        "reserved_steps":7*SLICE-debited.1,"audit_units":debited.0-m.remaining().0,
        "qualified":review["qualified"],"conflicts":conflicts,"status":review["status"],"outcomes":outcomes,
        "correct":counts[0],"wrong":counts[1],"abstain":counts[2]}),
    )
}

fn experiment(out: Option<&Path>, source: &str) -> Result<Vec<Value>, String> {
    validate(source)?;
    let mut reports = vec![];
    for lot in 0..4 {
        for policy in [Policy::Adaptive, Policy::Fixed] {
            reports.push(run(lot, policy, Trial::Standard, out, source)?);
        }
    }
    for trial in [
        Trial::OneUnit,
        Trial::Withdraw(0),
        Trial::Withdraw(1),
        Trial::Counterexample,
    ] {
        reports.push(run(0, Policy::Adaptive, trial, out, source)?);
    }
    Ok(reports)
}

fn main() -> Result<(), String> {
    let out = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    if let Some(dir) = &out {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let alternate = std::env::args_os()
        .nth(2)
        .map(std::fs::read_to_string)
        .transpose()
        .map_err(|e| e.to_string())?;
    for report in experiment(out.as_deref(), alternate.as_deref().unwrap_or(PRIMARY))? {
        println!("{report}");
    }
    Ok(())
}

#[test]
fn all_arms_and_controls() -> Result<(), String> {
    let results = experiment(None, PRIMARY)?;
    assert_eq!(results.len(), 12);
    Ok(())
}

#[test]
fn external_replay_cannot_replace_the_oracle_or_the_experiment() {
    for field in [
        "/oracle/transferred",
        "/capture",
        "/input/available_nl",
        "/tick",
    ] {
        let mut frames = PRIMARY.lines();
        let mut first: Value = serde_json::from_str(frames.next().unwrap()).unwrap();
        *first.pointer_mut(field).unwrap() = json!(123);
        let source = format!("{first}\n{}", frames.collect::<Vec<_>>().join("\n"));
        assert!(validate(&source).is_err(), "{field}");
    }
}
