//! A compact plan must represent exactly the same ordered alternatives and receipts.
use sha2::{Digest, Sha256};
use this_inert_generator::{
    AtomicUnit, Job, Refusal, Spec, commit_compact_with, commit_with, generate, generate_compact,
    tick_observe,
};

fn scenario() -> Spec {
    // At the byte limit, with escaped keys, a spare port and a non-lexical action order.
    let shared = "é".repeat(32);
    let other = "q\n\"\\";
    let jobs = [
        ("β".repeat(32), shared.as_str(), 0, 2, u16::MAX),
        ("a".into(), shared.as_str(), 2, 1, 0),
        ("z\t\"\\".into(), other, 1, 1, 3),
        ("A".into(), other, 0, 2, u16::MAX),
    ]
    .into_iter()
    .map(|(id, port, arrival, duration, reward)| Job {
        id,
        port: port.into(),
        arrival,
        duration,
        reward,
    })
    .collect();
    Spec {
        revision: 47,
        horizon: 4,
        capacities: [(shared, 1), (other.into(), 2), ("idle".into(), 1)].into(),
        jobs,
    }
}

fn store(s: &Spec) -> AtomicUnit {
    AtomicUnit {
        revision: s.revision,
        receipts: vec![],
    }
}

#[test]
fn compact_views_and_serialization_match_every_alternative() {
    let mut s = scenario();
    for n in (0..=s.jobs.len()).rev() {
        s.jobs.truncate(n);
        let full = generate(&s).unwrap();
        let compact = generate_compact(&s).unwrap();
        assert!(!compact.is_empty()); // Even zero jobs has the abstention.
        assert_eq!(compact.before(), full.before);
        assert_eq!(compact.revision(), full.revision);
        assert_eq!(compact.len(), full.alternatives.len());
        assert_eq!(compact.selected(), full.selected);
        let mut iter = compact.iter();
        for (i, expected) in full.alternatives.iter().enumerate() {
            assert_eq!(iter.len(), compact.len() - i);
            assert_eq!(iter.next().as_ref(), Some(expected));
            assert_eq!(compact.candidate(i).as_ref(), Some(expected));
        }
        assert_eq!(iter.next(), None);
        assert_eq!(compact.candidate(compact.len()), None);
        assert_eq!(compact.candidate(usize::MAX), None);
        assert_eq!(
            serde_json::to_vec(&compact).unwrap(),
            serde_json::to_vec(&full).unwrap()
        );
    }
}

#[test]
fn reordered_input_preserves_receipt_and_replay_cannot_observe_twice() {
    let mut s = scenario();
    let compact = generate_compact(&s).unwrap();
    s.jobs.reverse();
    let full = generate(&s).unwrap();
    let expected = commit_with(&s, &full, &mut store(&s), tick_observe).unwrap();
    let bytes = serde_json::to_vec(&full).unwrap();
    assert_eq!(
        expected.plan_digest,
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );

    let mut unit = store(&s);
    let receipt = commit_compact_with(&s, &compact, &mut unit, |input, actions| {
        assert!(std::ptr::eq(input, &s));
        tick_observe(input, actions)
    })
    .unwrap();
    assert_eq!(receipt, expected);
    let replay = commit_compact_with(&s, &compact, &mut unit, |_, _| panic!("stale"));
    assert_eq!(replay, Err(Refusal::Stale));
    assert_eq!(unit.receipts, [expected]);
    assert_eq!(unit.revision, s.revision + 1);
}

#[test]
fn changed_input_overflow_and_abstention_refuse_before_observation() {
    let mut s = scenario();
    let compact = generate_compact(&s).unwrap();
    let mut unit = store(&s);
    // Even an unused port changes the scenario without changing the selected jobs.
    s.capacities.insert("idle".into(), 2);
    assert_eq!(
        commit_compact_with(&s, &compact, &mut unit, |_, _| panic!("changed scenario")),
        Err(Refusal::Stale)
    );
    assert_eq!(unit.revision, s.revision);
    assert!(unit.receipts.is_empty());

    s.revision = u64::MAX;
    let overflow = s.clone();
    s.revision = 0;
    for job in &mut s.jobs {
        job.reward = 0;
    }
    for (spec, refusal) in [(overflow, Refusal::Stale), (s, Refusal::NoAction)] {
        let compact = generate_compact(&spec).unwrap();
        let mut unit = store(&spec);
        let result = commit_compact_with(&spec, &compact, &mut unit, |_, _| panic!("inadmissible"));
        assert_eq!(result, Err(refusal));
        assert_eq!(unit.revision, spec.revision);
        assert!(unit.receipts.is_empty());
    }
}

#[test]
fn failed_observations_do_not_advance_the_store() {
    let s = scenario();
    let plan = generate_compact(&s).unwrap();
    let mut unit = store(&s);
    let failed = commit_compact_with(&s, &plan, &mut unit, |_, _| Err(Refusal::IllegalAction));
    assert_eq!(failed, Err(Refusal::IllegalAction));
    let mismatched = commit_compact_with(&s, &plan, &mut unit, |s, actions| {
        let mut observed = tick_observe(s, actions)?;
        observed.score += 1;
        Ok(observed)
    });
    assert_eq!(mismatched, Err(Refusal::PredictionMismatch));
    assert_eq!(unit.revision, s.revision);
    assert!(unit.receipts.is_empty());
}

#[test]
fn compact_generation_enforces_input_and_traversal_limits() {
    let mut s = scenario();
    s.jobs[0].id.push('x');
    assert!(matches!(generate_compact(&s), Err(Refusal::InvalidSpec)));
    s = scenario();
    s.horizon = 16;
    s.jobs = (0..5)
        .map(|i| Job {
            id: i.to_string(),
            port: "idle".into(),
            arrival: 0,
            duration: 1,
            reward: 1,
        })
        .collect();
    assert!(matches!(generate_compact(&s), Err(Refusal::BudgetExceeded)));
}

#[cfg(feature = "harness")]
#[test]
fn compact_simulator_preserves_evidence_and_updates_its_parent() {
    use this_harness::pre_action::{Refusal as Rejection, Simulator};
    use this_inert_generator::harness::PortSimulator;
    let mut s = scenario();
    let mut full = PortSimulator::new(s.revision);
    let mut host = PortSimulator::new(s.revision);
    let (action, forecast) = full.simulate(&s).unwrap();
    let expected = full.apply_and_observe(action).unwrap();
    {
        let mut sim = host.compact();
        let (plan, predicted) = sim.simulate(&s).unwrap();
        assert_eq!(predicted, forecast);
        assert_eq!(sim.apply_and_observe(plan), Some(expected));
        assert_eq!(sim.simulate(&s).err(), Some(Rejection::InvalidScenario));
    }
    assert_eq!(host.applied(), 1);
    s.revision += 1;
    s.jobs.clear();
    assert_eq!(host.compact().simulate(&s).err(), Some(Rejection::NoAction));
    assert_eq!(host.applied(), 1);
}
