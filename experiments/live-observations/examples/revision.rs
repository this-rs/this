//! Contradiction -> bounded hypothesis generation -> fresh independent review.
#[path = "../src/inputs.rs"]
pub mod inputs;
use inputs::Case;
use serde_json::{Value, json};
use this_brain::monitor::key;
use this_inert_generator::descent::{instrument::*, research::Policy};
const S: u64 = 1_000_000;
const CHANNEL: &str = "3d.transferred";

fn probe(c: &Case) -> Test {
    Test {
        request: Request {
            instrument: key(CHANNEL),
            parameter: 0,
            parents: vec![],
        },
        predictions: vec![c.predictions[1], c.predictions[6]],
    }
}

fn measure(m: &mut Monitor, c: &Case) -> Result<usize, String> {
    let id = m.observe(&c.object, probe(c).request)?;
    check(m, id, std::slice::from_ref(c))?;
    Ok(id)
}

fn check_training(m: &mut Monitor, id: usize, cases: &[Case]) -> Result<(), String> {
    for n in m.explain(id).unwrap()["support"].as_array().unwrap() {
        let rid = n.as_u64().unwrap() as usize;
        check(m, rid, cases)?;
    }
    Ok(())
}
fn check(m: &mut Monitor, rid: usize, cases: &[Case]) -> Result<(), String> {
    let r = m.receipt(rid).unwrap();
    let c = cases
        .iter()
        .find(|c| c.object == r.origin.stamp.object)
        .unwrap();
    assert!(inputs::corroborate(m, rid, c.oracle["transferred"])?);
    Ok(())
}

fn run() -> Result<Value, String> {
    let mut m = Monitor::new(vec![], 6, 7 * S)?;
    let data = inputs::physical(&mut m, false, None)?;
    let initial = &data.cases[0];
    let counter = &data.cases[3];
    let source = m.diagnose(
        &initial.object,
        Inquiry {
            objective: key("3d/missing-bound"),
            causes: vec!["instant".into(), "infinite".into()],
            tests: vec![probe(initial)],
            policy: Policy::Adaptive,
            lambda: 1,
            units: 1,
            steps: 2 * S,
            slice: S,
        },
    )?;
    check_training(&mut m, source, &data.cases)?;
    let prediction = m.forecast(source, &counter.object, probe(counter))?;
    let rid = measure(&mut m, counter)?;
    assert_eq!(m.review_receipt(source, rid)?, Some(false));
    assert_eq!(m.explain(source).unwrap()["status"], "Contradiction");
    let mut cases = vec![];
    for (i, line) in include_str!("../captures/paired.jsonl").lines().enumerate() {
        if !matches!(i, 0..=3 | 10 | 11) {
            continue;
        }
        let mut v: Value = serde_json::from_str(line).unwrap();
        let oracle =
            serde_json::from_value(v.as_object_mut().unwrap().remove("oracle").unwrap()).unwrap();
        let frame: Frame = serde_json::from_value(v).unwrap();
        let predictions = inputs::uptake(&frame.input);
        let object = m.publish_frame("this-3d/porous/v1".into(), frame)?;
        cases.push(Case {
            object,
            predictions,
            oracle,
        });
    }
    let (reserve, train) = cases.split_at(4);
    let targets: Vec<_> = train.iter().map(|c| c.object.clone()).collect();
    let revised = m.revise_bounds(
        source,
        &targets,
        train.iter().map(probe).collect(),
        2,
        4 * S,
    )?;
    check_training(&mut m, revised, train)?;
    assert!(m.journal(revised)?.qualified(0).is_none());
    for c in reserve {
        m.forecast(revised, &c.object, probe(c))?;
    }
    let plan = m.plan_review(revised, 2, S)?;
    let receipts = plan
        .iter()
        .map(|&i| measure(&mut m, &reserve[i]))
        .collect::<Result<Vec<_>, _>>()?;
    assert!(m.review_group(revised, &receipts)?);
    assert!(m.replay(revised)?.qualified(0).is_some());
    assert_eq!(m.remaining(), (0, 0));
    let current = m.view();
    m.advance(&initial.object, initial_tick(&current) + 1)?;
    let retired = m.view();
    assert_eq!(current["receipts"], retired["receipts"]);
    assert!(m.journal(revised).is_err());
    assert_eq!(retired["diagnoses"][revised]["qualified"], false);
    if let Some(dir) = std::env::args_os().nth(1) {
        let path = std::path::Path::new(&dir);
        std::fs::create_dir_all(path).map_err(|e| e.to_string())?;
        for (name, doc) in [("revision", &current), ("retired", &retired)] {
            std::fs::write(
                path.join(format!("{name}.json")),
                serde_json::to_vec(doc).unwrap(),
            )
            .map_err(|e| e.to_string())?;
        }
    }
    let d = &current["diagnoses"][revised];
    Ok(
        json!({"source_prediction":prediction,"counterexample":counter.oracle["transferred"],"old_status":current["diagnoses"][source]["status"],"version":d["journal"]["study"]["revision"],"discovery":d["revision"],"selected":d["remaining"],"plan":plan,"evidence":receipts,"qualified":d["qualified"],"after_expiry":retired["diagnoses"][revised]["status"],"units":current["receipts"].as_array().unwrap().len(),"reserved_steps":7*S}),
    )
}
fn initial_tick(v: &Value) -> u64 {
    v["receipts"][0]["origin"]["stamp"]["tick"]
        .as_u64()
        .unwrap()
}

fn main() -> Result<(), String> {
    println!("{}", run()?);
    Ok(())
}

#[test]
fn discovery_needs_new_evidence() -> Result<(), String> {
    let v = run()?;
    assert_eq!(v["selected"], json!(["min-v1(0,1)"]));
    assert_eq!(v["after_expiry"], "Invalidated");
    Ok(())
}
