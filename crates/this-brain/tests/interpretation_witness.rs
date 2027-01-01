//! Isolated test entry; copy to crates/this-brain/tests/interpretation_witness.rs
//! and companions to tests/interpretation_lens/ in the dedicated qualification copy.
#[path = "interpretation_lens/interpretation_planner.rs"]
mod interpretation_planner;
use interpretation_planner::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;
use this_brain::resolve::Limits;
fn cases() -> Vec<AdmittedInterpretations> {
    let g: Value =
        serde_json::from_str(include_str!("interpretation_lens/graph-readback.json")).unwrap();
    let annotated: Vec<Value> =
        serde_json::from_str(include_str!("interpretation_lens/admitted-fixture.json")).unwrap();
    let ff = g["facts"].as_array().unwrap();
    let ii = g["candidates"].as_array().unwrap();
    let rr = g["requirements"].as_array().unwrap();
    let rf = g["about"].as_array().unwrap();
    let mut result = vec![];
    assert_eq!(ff.len(), 206);
    assert_eq!(ii.len(), 97);
    assert_eq!(rr.len(), 230);
    assert_eq!(rf.len(), 230);
    let links = rf
        .iter()
        .map(|r| (r[0].as_str().unwrap(), r[1].as_str().unwrap()))
        .collect::<BTreeMap<_, _>>();
    let fkeys = ff
        .iter()
        .map(|r| (r[3].as_str().unwrap(), r))
        .collect::<BTreeMap<_, _>>();
    for (i, c) in g["cases"].as_array().unwrap().iter().enumerate() {
        assert_eq!(c[0].as_u64().unwrap() as usize, i);
        let stamp = ScopeStamp {
            scope: format!("synthetic-case-{i}"),
            epoch: 1,
            version: 1,
        };
        let mut evidence = ff
            .iter()
            .filter(|f| f[0].as_u64().unwrap() as usize == i)
            .map(|f| Evidence {
                stamp: stamp.clone(),
                atom: f[1].as_str().unwrap().into(),
                truth: match f[2].as_str().unwrap() {
                    "true" => Some(true),
                    "false" => Some(false),
                    "open" => None,
                    _ => panic!("fixture status"),
                },
                provenance: f[4].as_str().unwrap().into(),
            })
            .collect::<Vec<_>>();
        // Deliberately contradictory structured fixture; both observations are synthetic,
        // not native journal records. The contradiction flag was read from Case node.
        if !c[2].as_str().unwrap().is_empty() {
            evidence.push(Evidence {
                stamp: stamp.clone(),
                atom: c[2].as_str().unwrap().into(),
                truth: Some(false),
                provenance: format!("synthetic-case-marker-{i}"),
            })
        }
        let mut candidates = ii
            .iter()
            .filter(|r| r[0].as_u64().unwrap() as usize == i)
            .collect::<Vec<_>>();
        candidates.sort_by_key(|r| r[2].as_u64().unwrap());
        let readings = candidates
            .iter()
            .map(|r| {
                let key = r[1].as_str().unwrap();
                let mut requirements = rr
                    .iter()
                    .filter(|q| q[0].as_str() == Some(key))
                    .map(|q| {
                        let f = fkeys[links[q[1].as_str().unwrap()]];
                        assert_eq!(f[0].as_u64().unwrap() as usize, i);
                        format!(
                            "{}{}",
                            if q[2].as_bool().unwrap() { "!" } else { "" },
                            f[1].as_str().unwrap()
                        )
                    })
                    .collect::<Vec<_>>();
                requirements.sort();
                Reading {
                    intent: r[3].as_str().unwrap().into(),
                    focus: r[4].as_str().unwrap().into(),
                    time: r[5].as_str().unwrap().into(),
                    requirements,
                }
            })
            .collect::<Vec<_>>();
        let expected =
            serde_json::from_value::<Vec<Reading>>(annotated[i]["candidates"].clone()).unwrap();
        assert_eq!(readings, expected);
        result.push(AdmittedInterpretations {
            stamp,
            evidence,
            readings,
        });
    }
    result
}
#[test]
fn exact_heldout_graph_readback_resolves_multiple_interpretations() {
    let cases = cases();
    assert_eq!(cases.len(), 46);
    let mut baseline_ok = 0;
    let mut explore_ok = 0;
    let mut preserved = 0;
    let mut improved = 0;
    let mut calls = 0;
    let mut fixed = 0.;
    let mut explore = 0.;
    for (i, c) in cases.iter().enumerate() {
        let (verdicts, target) = oracle(c).unwrap();
        let s = Instant::now();
        let baseline = preselected_baseline(c, Limits::QUICK).unwrap();
        fixed += s.elapsed().as_secs_f64() * 1000.;
        let s = Instant::now();
        let result = plan(c, Limits::QUICK).unwrap();
        explore += s.elapsed().as_secs_f64() * 1000.;
        assert_eq!(result.decision, target, "case {i}: {:?}", result.base);
        if !verdicts.is_empty() {
            assert_eq!(result.eligible, verdicts, "case {i}")
        } else {
            assert_eq!(result.base["status"], "contradiction");
            assert_eq!(result.base["conflict"]["proved"], true);
        }
        calls += result.calls;
        assert!(result.calls <= 2);
        if baseline == target {
            baseline_ok += 1;
            preserved += 1
        } else {
            improved += 1
        }
        explore_ok += 1;
        assert!(!matches!(result.decision, Decision::Selected(_)) || result.joint.is_some());
    }
    assert_eq!(baseline_ok, 10);
    assert_eq!(explore_ok, 46);
    assert_eq!(preserved, 10);
    assert_eq!(improved, 36);
    println!(
        "{}",
        json!({"fixture":"actual Obrain-readback structured fixtures, native This proof, independent exhaustive oracle","cases":46,"baseline":baseline_ok,"explore":explore_ok,"preserved":preserved,"improved":improved,"solver_calls":calls,"fixed_ms":fixed,"explore_ms":explore})
    );
}
#[test]
fn budget_and_scope_refusal() {
    let mut c = cases().remove(0);
    let mut tiny = Limits::QUICK;
    tiny.search.steps = 0;
    tiny.checks = 0;
    let r = plan(&c, tiny).unwrap();
    assert!(
        !matches!(r.decision, Decision::Selected(_)),
        "budget cannot certify selection"
    );
    c.evidence[0].stamp.epoch += 1;
    assert_eq!(plan(&c, Limits::QUICK).unwrap_err(), Refusal::Scope);
    let mut c = cases().remove(0);
    c.readings[0].requirements.push("made_up_fact".into());
    assert_eq!(
        plan(&c, Limits::QUICK).unwrap_err(),
        Refusal::MalformedReading
    );
}
#[test]
fn one_possible_but_unqualified_does_not_invent_evidence() {
    let stamp = ScopeStamp {
        scope: "synthetic".into(),
        epoch: 1,
        version: 1,
    };
    let c = AdmittedInterpretations {
        stamp: stamp.clone(),
        evidence: vec![
            Evidence {
                stamp: stamp.clone(),
                atom: "unknown_fact".into(),
                truth: None,
                provenance: "fixture-open".into(),
            },
            Evidence {
                stamp: stamp.clone(),
                atom: "other".into(),
                truth: Some(false),
                provenance: "fixture-refuted".into(),
            },
        ],
        readings: vec![
            Reading {
                intent: "recall".into(),
                focus: "candidate-a".into(),
                time: "past".into(),
                requirements: vec!["unknown_fact".into()],
            },
            Reading {
                intent: "recall".into(),
                focus: "candidate-b".into(),
                time: "now".into(),
                requirements: vec!["other".into()],
            },
        ],
    };
    let r = plan(&c, Limits::QUICK).unwrap();
    assert_eq!(r.decision, Decision::NeedsEvidence);
    assert_eq!(r.eligible[0], Verdict::Open);
    assert_eq!(
        r.choices[0],
        Verdict::Follows,
        "joint choice forces candidate but cannot create base evidence"
    );
}
