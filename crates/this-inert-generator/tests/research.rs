#![cfg(feature = "composition")]

use serde_json::{Value, json};
use this_inert_generator::descent::research::*;

const SLICE: u64 = 1_000_000;

fn factor(id: &str, scope: Scope, n: usize) -> Factor {
    Factor {
        id: id.into(),
        scope,
        models: (0..n).map(|i| format!("h{i}")).collect(),
    }
}

fn probe(factor: usize, context: &str, cost: u32, labels: &str) -> Experiment {
    Experiment {
        factor,
        context: context.into(),
        predictions: labels.chars().map(|c| c.to_string()).collect(),
        cost,
    }
}

fn study() -> Study {
    Study {
        objective: "contrast".into(),
        revision: 3,
        factors: vec![factor("f", Scope::Unknown, 2)],
        pool: vec![probe(0, "x", 2, "ab"), probe(0, "y", 3, "ab")],
        grafts: vec![],
        policy: Policy::Adaptive,
        lambda: 1,
        units: 5,
        steps: 6 * SLICE,
        slice: SLICE,
    }
}

fn sample(value: &str) -> Sample {
    Sample {
        source: "instrument".into(),
        value: value.into(),
    }
}

fn select(j: &mut Journal) -> usize {
    let mut selected = None;
    j.step(|i| {
        selected = Some(i);
        sample("a")
    })
    .unwrap()
    .unwrap();
    selected.unwrap()
}

fn replay(s: &Study, j: &Journal) -> Journal {
    let checkpoint = j.checkpoint().unwrap();
    let next = Journal::restore(s.clone(), &checkpoint).unwrap();
    assert_eq!(next.remaining(), j.remaining());
    assert_eq!(next.checkpoint().unwrap(), checkpoint);
    next
}

#[test]
fn contracts_reject_aliases_bad_shapes_and_out_of_range_prices() {
    let mutations: &[fn(&mut Study)] = &[
        |s| s.factors.push(s.factors[0].clone()),
        |s| s.factors[0].models[0] = "h1".into(),
        |s| s.pool[1].context = "x".into(),
        |s| s.pool[1].predictions.clear(),
        |s| s.pool[0].factor = usize::MAX,
        |s| s.pool[0].cost = 0,
        |s| s.pool[0].cost = u32::MAX,
        |s| s.lambda = u32::MAX,
        |s| s.slice = 0,
        |s| s.slice = u64::MAX,
    ];
    for change in mutations {
        let mut s = study();
        change(&mut s);
        assert!(Journal::new(s).is_err());
    }
}

#[test]
fn global_limits_precede_access_to_the_oracle() {
    for policy in [Policy::Adaptive, Policy::Fixed, Policy::InOrder] {
        for (units, steps) in [(1, 2 * SLICE), (5, 2 * SLICE - 1)] {
            let mut j = Journal::new(Study {
                policy,
                units,
                steps,
                ..study()
            })
            .unwrap();
            assert_eq!(j.step(|_| panic!("over budget")), Ok(None));
            assert_eq!(j.remaining(), (units, steps));
        }
    }
}

#[test]
fn proof_exhaustion_and_invalid_readings_survive_restart_without_free_retries() {
    let s = Study {
        // The cheaper partition forbids the cheap second operator.
        factors: vec![factor("f", Scope::Unknown, 4)],
        pool: vec![probe(0, "x", 2, "aabb"), probe(0, "y", 3, "aaab")],
        slice: 1,
        steps: 2,
        ..study()
    };
    let mut j = Journal::new(s.clone()).unwrap();
    assert!(j.step(|_| panic!("uncertified choice")).is_err());
    assert_eq!(j.remaining(), (5, 0));
    assert_eq!(replay(&s, &j).step(|_| panic!()), Ok(None));

    let mut j = Journal::new(study()).unwrap();
    assert!(j.step(|_| sample(" ")).is_err());
    assert_eq!(j.remaining(), (3, 4 * SLICE));
    let next = replay(&study(), &j);
    assert_eq!(next.rounds().count(), 0);
    assert_eq!(next.live(0).unwrap(), [0, 1]);
    assert!(next.qualified(0).is_none());
}

#[test]
fn projection_failure_debits_a_purchased_sample_without_pruning_models() {
    let s = Study {
        factors: vec![factor("f", Scope::Unknown, 32)],
        pool: vec![probe(0, "x", 3, "abcdefghijklmnopqrstuvwxyz012345")],
        policy: Policy::InOrder,
        slice: 1_000,
        steps: 2_000,
        ..study()
    };
    let mut j = Journal::new(s.clone()).unwrap();
    assert!(j.step(|_| sample("a")).is_err());
    assert_eq!(j.remaining(), (2, 0));
    let next = replay(&s, &j);
    assert_eq!(next.live(0).unwrap().len(), 32);
    assert_eq!(next.rounds().count(), 0);
}

#[test]
fn failed_withdrawal_preserves_the_head_and_charges_the_rebuild() {
    // After the first purchase, the second projection has just one class.
    // Removing the first premise must rebuild all 32 distinct classes.
    let s = Study {
        factors: vec![factor("f", Scope::Unknown, 32)],
        pool: vec![
            probe(0, "x", 2, &format!("a{}", "b".repeat(31))),
            probe(0, "y", 3, "abcdefghijklmnopqrstuvwxyz012345"),
        ],
        policy: Policy::InOrder,
        slice: 1_000,
        steps: 5_000,
        ..study()
    };
    let mut j = Journal::new(s.clone()).unwrap();
    assert_eq!(select(&mut j), 0);
    assert_eq!(select(&mut j), 1);
    assert!(j.withdraw(0, "recheck".into()).is_err());
    let j = replay(&s, &j);
    assert_eq!(j.live(0).unwrap(), [0]);
    assert_eq!(j.remaining(), (0, 0));
}

#[test]
fn contradiction_suspends_and_withdrawal_reopens_from_the_surviving_evidence() {
    let mut j = Journal::new(study()).unwrap();
    assert_eq!(select(&mut j), 0);
    assert_eq!(j.live(0).unwrap(), [0]);
    assert!(j.qualified(0).is_none());
    assert_eq!(j.step(|_| sample("b")), Ok(Some(1)));
    assert!(j.live(0).unwrap().is_empty());
    let conflict = j.rounds().last().unwrap().1.clone();
    assert_eq!(conflict.reuse, Reuse::Suspend);
    assert_eq!(conflict.depends, [0]);
    assert_eq!(conflict.refuted, [0]);

    let mut j = replay(&study(), &j);
    j.withdraw(0, "faulty first reading".into()).unwrap();
    assert_eq!(j.live(0).unwrap(), [1]);
    assert_eq!(j.penalty(Method::Refute), 10);
    assert!(j.withdraw(0, "already withdrawn".into()).is_err());
    j.withdraw(1, "retire second reading".into()).unwrap();
    let j = replay(&study(), &j);
    assert_eq!(j.live(0).unwrap(), [0, 1]);
    assert_eq!(j.rounds().last().unwrap().1, &conflict);
    assert_eq!(j.remaining(), (0, 0));
}

#[test]
fn checkpoint_cannot_supply_a_different_plan_or_proof() {
    let mut j = Journal::new(study()).unwrap();
    select(&mut j);
    let bytes = j.checkpoint().unwrap();
    assert!(
        Journal::restore(
            Study {
                revision: 4,
                ..study()
            },
            &bytes
        )
        .is_err()
    );
    for (field, value) in [
        ("selection/plan/selected", json!([1, 1, 1])),
        ("projection/evidence", Value::Null),
        ("after", json!([1])),
        ("cost", json!(1)),
        ("alternatives", json!([])),
    ] {
        let mut log: Value = serde_json::from_slice(&bytes).unwrap();
        *log.pointer_mut(&format!("/events/0/Acquire/{field}"))
            .unwrap() = value;
        assert!(Journal::restore(study(), &serde_json::to_vec(&log).unwrap()).is_err());
    }
}

#[test]
fn a_price_changes_which_partition_is_worth_buying() {
    for (lambda, units, chosen, remaining) in [(1, 3, 0, 0), (500, 3, 1, 1), (1, 2, 1, 0)] {
        let mut j = Journal::new(Study {
            factors: vec![factor("f", Scope::Unknown, 3)],
            pool: vec![probe(0, "full", 3, "abc"), probe(0, "coarse", 2, "abb")],
            units,
            lambda,
            ..study()
        })
        .unwrap();
        assert_eq!(select(&mut j), chosen);
        assert_eq!(j.remaining(), (remaining, 4 * SLICE));
    }
}

#[test]
fn empirical_method_credit_reverses_the_choice_on_untouched_factors() {
    // Equal normalized partition quality. The binary probe costs one extra
    // unit but permits Refute. Only the unrelated calibration observes a
    // five-way split, so it changes the operator price, never either theory.
    let mut s = Study {
        factors: vec![
            factor("balanced", Scope::Universal, 4),
            factor("binary", Scope::Unknown, 2),
            factor("calibration", Scope::Unknown, 5),
        ],
        pool: vec![probe(0, "pairs", 1, "aabb"), probe(1, "binary", 2, "ab")],
        units: 4,
        steps: 4 * SLICE,
        ..study()
    };
    let mut cold = Journal::new(s.clone()).unwrap();
    s.pool.push(probe(2, "five", 1, "abcde"));
    s.units += 1;
    s.steps += 2 * SLICE;
    let mut trained = Journal::new(s.clone()).unwrap();
    assert_eq!(select(&mut trained), 2);
    let mut warm = replay(&s, &trained);
    assert_eq!(warm.remaining(), cold.remaining());
    for f in 0..2 {
        assert_eq!(warm.live(f), cold.live(f));
    }
    assert_eq!(cold.penalty(Method::Refute), 10);
    assert_eq!(warm.penalty(Method::Refute), 4);
    assert_eq!(select(&mut cold), 0);
    assert_eq!(select(&mut warm), 1);
    let methods = &warm.rounds().last().unwrap().1.methods;
    assert!(methods.contains(&Method::Refute) && methods.contains(&Method::Diversify));
    trained.withdraw(0, "miscalibrated".into()).unwrap();
    assert_eq!(trained.penalty(Method::Refute), 10);
}
