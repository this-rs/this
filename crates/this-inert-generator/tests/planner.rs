//! Differential check against a small exhaustive clock, with no pruning by load.
use std::cmp::Reverse;
use this_inert_generator::{
    Action, AtomicUnit, Candidate, Job, Refusal, Spec, best_candidate, commit_with, generate,
    generate_compact, tick_observe,
};

fn fixture(n: u8, horizon: u8, capacity: u8) -> Spec {
    Spec {
        revision: 0,
        capacities: [("p".into(), capacity), ("q".into(), 1)].into(),
        jobs: (0..n)
            .rev()
            .map(|j| Job {
                id: format!("j{j}"),
                port: if j % 3 == 2 { "q" } else { "p" }.into(),
                arrival: j % 2,
                duration: 1 + (j / 2) % 2,
                reward: u16::from(j % 3),
            })
            .collect(),
        horizon,
    }
}

#[test]
fn every_schedule_matches_clock_and_canonical_order() {
    for h in 1..=4 {
        for cap in 1..=3 {
            for n in 0..=4 {
                let s = fixture(n, h, cap);
                // h distinct start times and one abstention for each job.
                let radix = usize::from(h) + 1;
                let mut expected = Vec::new();
                for mut code in 0..radix.pow(u32::from(n)) {
                    let mut actions = vec![];
                    for job in &s.jobs {
                        let start = (code % radix) as u8;
                        code /= radix;
                        if start < h {
                            actions.push(Action {
                                start,
                                job: job.id.clone(),
                            });
                        }
                    }
                    actions.sort();
                    if let Ok(prediction) = tick_observe(&s, &actions) {
                        expected.push(Candidate {
                            actions,
                            prediction,
                        });
                    }
                }
                expected.sort_by_key(|a| {
                    (
                        Reverse(a.prediction.score),
                        Reverse(a.prediction.finished.len()),
                        a.prediction.makespan,
                        a.actions.clone(),
                    )
                });
                let plan = generate(&s).unwrap();
                assert_eq!(
                    plan.selected,
                    expected.iter().position(|a| a.prediction.score > 0)
                );
                assert_eq!(plan.alternatives, expected);
                assert_eq!(
                    best_candidate(&s).unwrap().as_ref(),
                    plan.selected.map(|i| &expected[i])
                );
                if plan.selected.is_some() {
                    let r =
                        commit_with(&s, &plan, &mut AtomicUnit::default(), tick_observe).unwrap();
                    use sha2::{Digest, Sha256};
                    let old_digest = Sha256::digest(serde_json::to_vec(&plan).unwrap());
                    assert_eq!(
                        r.plan_digest,
                        old_digest
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>()
                    );
                }
            }
        }
    }
}

#[test]
fn validate_unused_alternatives_before_observing() {
    let s = fixture(4, 4, 2);
    let mut store = AtomicUnit::default();
    for change in 0..4 {
        let mut p = generate(&s).unwrap();
        match change {
            0 => p.alternatives.last_mut().unwrap().prediction.score += 1,
            1 => {
                p.alternatives.pop();
            }
            2 => p.alternatives.swap(1, 2),
            _ => p.selected = None,
        }
        let result = commit_with(&s, &p, &mut store, |_, _| panic!("untrusted plan"));
        assert_eq!(result, Err(Refusal::UntrustedPlan));
        assert!(store.receipts.is_empty());
        assert_eq!(store.revision, 0);
    }
}

#[test]
fn bounds_apply_before_materialization() {
    let mut s = fixture(6, 16, 3);
    for j in &mut s.jobs {
        j.duration = 1;
        j.arrival = 0;
    }
    assert_eq!(generate(&s), Err(Refusal::BudgetExceeded));
    s.jobs.clear();
    s.capacities.insert("é".repeat(32), 1);
    assert!(generate(&s).is_ok());
    s.capacities.insert("x".repeat(65), 1);
    assert_eq!(generate(&s), Err(Refusal::InvalidSpec));
    assert_eq!(best_candidate(&s), Err(Refusal::InvalidSpec));
    assert_eq!(tick_observe(&s, &[]), Err(Refusal::InvalidSpec));
}

#[test]
fn preview_observes_the_exact_state_limit_including_abstentions() {
    fn requests(arrivals: [u8; 6], ports: [&str; 6], p_capacity: u8) -> Spec {
        Spec {
            revision: 3,
            horizon: 16,
            capacities: [("p".into(), p_capacity), ("q".into(), 3), ("r".into(), 1)].into(),
            jobs: arrivals
                .into_iter()
                .zip(ports)
                .enumerate()
                .map(|(i, (arrival, port))| Job {
                    id: i.to_string(),
                    port: port.to_owned(),
                    arrival,
                    duration: 1,
                    reward: 1,
                })
                .collect(),
        }
    }

    // Nodes per depth, including the root: 1 + 6 + 43 + 86 + 1_204 + 13_244 + 185_416.
    let at = requests([11, 9, 15, 3, 6, 3], ["p", "p", "q", "q", "q", "r"], 1);
    let winner = best_candidate(&at).unwrap().unwrap();
    let plan = generate_compact(&at).unwrap();
    assert_eq!(plan.len(), 185_416);
    assert_eq!(plan.candidate(plan.selected().unwrap()).unwrap(), winner);
    assert_eq!(winner.prediction.score, 6);
    assert_eq!(winner.prediction.makespan, 16);
    assert_eq!(
        winner.prediction,
        tick_observe(&at, &winner.actions).unwrap()
    );

    // 1 + 2 + 18 + 180 + 900 + 11_700 + 187_200. No partial result may escape.
    let over = requests([15, 8, 7, 12, 4, 1], ["p", "p", "p", "q", "q", "q"], 3);
    assert_eq!(best_candidate(&over), Err(Refusal::BudgetExceeded));
    assert_eq!(generate(&over), Err(Refusal::BudgetExceeded));
    assert!(matches!(
        generate_compact(&over),
        Err(Refusal::BudgetExceeded)
    ));
}

#[test]
fn preview_preserves_ties_zero_rewards_and_job_permutations() {
    let mut s = fixture(3, 1, 1);
    for (j, id) in s.jobs.iter_mut().zip(["idle", "β", "a"]) {
        j.id = id.into();
        j.duration = 1;
        j.arrival = 0;
        j.reward = if id == "idle" { 0 } else { u16::MAX };
    }
    // "a" and "β" compete on p, while the unrewarded q job breaks the tie on length.
    let selected = best_candidate(&s).unwrap().unwrap();
    assert_eq!(selected.prediction.finished, ["a", "idle"]);
    assert_eq!(selected.prediction.score, u32::from(u16::MAX));
    s.jobs.reverse();
    assert_eq!(best_candidate(&s).unwrap().as_ref(), Some(&selected));
    for job in &mut s.jobs {
        job.reward = 0;
    }
    assert_eq!(best_candidate(&s), Ok(None));
}

#[cfg(feature = "harness")]
#[test]
fn preview_reports_the_same_forecast_or_refusal_as_simulation() {
    use this_harness::pre_action::{Refusal as Rejection, Simulator};
    use this_inert_generator::harness::PortSimulator;
    for h in 1..=4 {
        for cap in 1..=3 {
            for n in 0..=4 {
                let mut s = fixture(n, h, cap);
                let sim = PortSimulator::new(s.revision);
                let reference = sim.simulate(&s).map(|(_, f)| f);
                assert_eq!(sim.forecast(&s), reference);
                s.jobs.reverse();
                assert_eq!(sim.forecast(&s), reference);
                assert_eq!(sim.applied(), 0);
            }
        }
    }
    let mut s = fixture(2, 4, 1);
    for (host, revision) in [(0, 1), (u64::MAX, u64::MAX)] {
        let sim = PortSimulator::new(host);
        s.revision = revision;
        assert_eq!(sim.forecast(&s), Err(Rejection::InvalidScenario));
        assert_eq!(sim.forecast(&s), sim.simulate(&s).map(|(_, f)| f));
    }
    s.revision = 0;
    let mut sim = PortSimulator::new(0);
    let (action, forecast) = sim.simulate(&s).unwrap();
    assert_eq!(sim.forecast(&s), Ok(forecast));
    sim.apply_and_observe(action).unwrap();
    assert_eq!(sim.forecast(&s), Err(Rejection::InvalidScenario));
    assert_eq!(sim.applied(), 1);
}
