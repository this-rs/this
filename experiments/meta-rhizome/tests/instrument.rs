#![cfg(feature = "obrain")]
//! The monitor submits the native Journal bytes directly to the existing
//! adapter. Reopening historical evidence cannot undo live invalidation.
use serde_json::{Value, json};
use this_inert_generator::descent::{instrument::*, research::Policy};
use this_meta_rhizome::obrain::Archive;

#[test]
fn archived_sample_is_exact_and_keeps_its_original_scope() -> Result<(), String> {
    let key = |id: &str| Key {
        id: id.to_owned(),
        version: 1,
    };
    let mut m = Monitor::new(vec![], 1, 2_000_000)?;
    let spec = counter("checks")?;
    m.register_counter("checks", Capability::Allowed)?;
    use this_inert_generator::descent::composition::{Part, Problem, Session, Variant};
    let problem = Problem {
        id: "gate".into(),
        parts: vec![Part {
            id: "port".into(),
            revision: 1,
            kind: "flag".into(),
            scale: 1,
            inputs: Default::default(),
            options: vec![Variant {
                tool: "flag".into(),
                value: "ready".into(),
                cost: 1,
            }],
        }],
        ..Problem::default()
    };
    let report = Session::default().solve(&problem, 100_000)?;
    let object = key("run");
    m.publish_report(
        Stamp {
            object: object.clone(),
            context: "sealed run".into(),
            stream: "host".into(),
            epoch: 2,
            capture: 3,
            tick: 7,
            hz: 50,
        },
        &problem,
        &report,
    )?;
    let checks = report.work.checks as i64;
    let id = m.diagnose(
        &object,
        Inquiry {
            objective: key("replay"),
            causes: vec!["cold".into(), "off-by-one".into()],
            tests: vec![Test {
                request: Request {
                    instrument: spec.key,
                    parameter: 0,
                    parents: vec![],
                },
                predictions: vec![checks, checks + 1],
            }],
            policy: Policy::Adaptive,
            lambda: 1,
            units: 1,
            steps: 1_000_000,
            slice: 500_000,
        },
    )?;
    let bytes = m.journal(id)?.checkpoint()?;
    let snapshot = m.explain(id).unwrap();
    let study = serde_json::from_value(snapshot["journal"]["study"].clone()).unwrap();
    let mut db = Archive::temporary()?;
    db.append(0, &bytes)?;
    let (_, restored) = db.resume(study)?;
    assert_eq!(restored.checkpoint()?, bytes);
    let sample = &restored.rounds().next().unwrap().1.sample;
    assert_eq!(sample.source, m.receipt(0).unwrap().proof);
    assert_eq!(sample.value, checks.to_string());
    m.advance(&object, 8)?;
    assert!(m.journal(id).is_err());
    assert_eq!(m.explain(id).unwrap()["remaining"], json!([]));
    let history: Value = serde_json::from_slice(&db.reopen(1)?).unwrap();
    assert_eq!(history, snapshot["journal"]);
    Ok(())
}
