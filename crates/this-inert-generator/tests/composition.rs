#![cfg(feature = "composition")]

use this_descriptor::module::{ArgSource, MAX_USAGE_STEPS};
use this_inert_generator::descent::composition::*;
use this_inert_generator::resolve::{Level, Verdict, graph::Standing};

const STEPS: u64 = 2_000_000;

fn bits(n: usize) -> Problem {
    Problem {
        id: "circuit".into(),
        revision: 1,
        target: n - 1,
        parts: (0..n)
            .map(|i| Part {
                id: format!("bit_{i}"),
                kind: "bit".into(),
                scale: i as u32,
                revision: 1,
                inputs: Default::default(),
                options: (0..2)
                    .map(|j| Variant {
                        tool: format!("read_{i}_{j}"),
                        value: j.to_string(),
                        cost: j,
                    })
                    .collect(),
            })
            .collect(),
        ..Problem::default()
    }
}

fn wire(p: &mut Problem, from: usize, to: usize) {
    p.parts[to].inputs.insert(
        format!("in_{from}"),
        Port {
            part: from,
            kind: "bit".into(),
        },
    );
}

fn observe(i: usize, value: usize) -> Observation {
    Observation {
        id: format!("observe_{i}"),
        revision: 1,
        standing: Standing::Known,
        rejects: vec![(i, 1 - value)],
    }
}

fn parity() -> Problem {
    let mut p = bits(3);
    wire(&mut p, 0, 2);
    wire(&mut p, 1, 2);
    for a in 0..2 {
        for b in 0..2 {
            p.forbidden.push(vec![(0, a), (1, b), (2, 1 - (a ^ b))]);
        }
    }
    p.probes.push(Probe {
        id: "read_output".into(),
        cost: 1,
        outcomes: [("0".into(), "off".into()), ("1".into(), "on".into())].into(),
    });
    p
}

#[test]
fn neither_input_decides_parity_but_the_joint_proof_does() {
    let mut s = Session::default();
    let mut p = parity();
    for a in 0..2 {
        for b in 0..2 {
            let pair = [observe(0, a), observe(1, b)];
            for single in &pair {
                p.observations = vec![single.clone()];
                let r = s.solve(&p, STEPS).unwrap();
                assert_eq!(
                    r.conclusion,
                    Conclusion::Ambiguous {
                        values: vec!["0".into(), "1".into()],
                        next: Some("read_output".into())
                    }
                );
            }
            p.observations = pair.into();
            let r = s.solve(&p, STEPS).unwrap();
            assert_eq!(r.conclusion, Conclusion::Certain((a ^ b).to_string()));
            let why = &r.proof().unwrap().reasons()[a ^ b];
            assert_eq!(
                (why.verdict, why.level),
                (Verdict::Follows, Some(Level::Certain))
            );
            assert!(why.proof.is_some() && !why.from.is_empty());
            assert!(r.verify(&p, STEPS));
            let plan = r.plan.unwrap();
            assert_eq!(plan.selected, vec![a, b, a ^ b]);
            for i in 0..2 {
                assert_eq!(
                    plan.usages[0].steps[2].args[&format!("in_{i}")],
                    ArgSource::Step {
                        index: i,
                        field: "value".into()
                    }
                );
            }
        }
    }
}

#[test]
fn all_pairs_extend_but_the_triple_is_impossible_across_scales() {
    let mut p = bits(3);
    p.forbidden.push(vec![(0, 1), (1, 1), (2, 1)]);
    let mut s = Session::default();
    for absent in 0..3 {
        p.observations = (0..3)
            .filter(|i| *i != absent)
            .map(|i| observe(i, 1))
            .collect();
        let r = s.solve(&p, STEPS).unwrap();
        assert_eq!(r.plan.unwrap().selected[absent], 0);
    }
    p.observations.push(observe(2, 1));
    let r = s.solve(&p, STEPS).unwrap();
    assert!(r.plan.is_none());
    assert_eq!(r.conclusion, Conclusion::Impossible);
    assert!(r.proof().unwrap().conflict().unwrap().proof.is_some());
}

#[test]
fn minority_choice_is_kept_and_empirical_weights_never_settle_a_bit() {
    let mut p = bits(2);
    let mut s = Session::default();
    p.forbidden = vec![vec![(0, 0), (1, 1)], vec![(0, 1), (1, 0)]];
    let mut measurement = observe(0, 0);
    measurement.standing = Standing::Assumed(100);
    p.observations.push(measurement);
    for preferred in [1, 0] {
        p.observations[0].rejects = vec![(0, 1 - preferred)];
        let r = s.solve(&p, STEPS).unwrap();
        assert_eq!(r.plan.unwrap().selected, [preferred, preferred]);
        assert!(matches!(
            r.conclusion,
            Conclusion::Ambiguous { next: None, .. }
        ));
    }
    p.observations.push(observe(1, 1));
    let r = s.solve(&p, STEPS).unwrap();
    assert_eq!(r.conclusion, Conclusion::Certain("1".into()));
    assert_eq!(r.plan.unwrap().cost, 102);
}

#[test]
fn distinct_tools_same_projection_need_no_probe() {
    let mut p = parity();
    p.parts[2].options[1].value = "0".into();
    p.probes[0].outcomes.remove("1");
    let r = Session::default().solve(&p, STEPS).unwrap();
    assert_eq!(r.conclusion, Conclusion::Certain("0".into()));
    assert_eq!(r.proof().unwrap().reasons().len(), 1);
}

#[test]
fn a_long_shared_dag_is_checked_and_cut_at_the_descriptor_limit() {
    let mut p = bits(3 * MAX_USAGE_STEPS + 1);
    for i in 1..p.parts.len() {
        wire(&mut p, i - 1, i);
    }
    wire(&mut p, 0, 2);
    wire(&mut p, 0, MAX_USAGE_STEPS);
    let mut s = Session::default();
    let plan = s.solve(&p, STEPS).unwrap().plan.unwrap();
    assert_eq!(plan.order, (0..p.parts.len()).collect::<Vec<_>>());
    assert_eq!(plan.usages.len(), 4);
    assert_eq!(
        plan.usages[1].steps[0].args["in_0"],
        ArgSource::Param {
            name: "part_0".into()
        }
    );
    assert_eq!(
        plan.usages.iter().map(|u| u.steps.len()).sum::<usize>(),
        p.parts.len()
    );
    wire(&mut p, 2, 0);
    assert!(s.solve(&p, STEPS).unwrap_err().contains("cycle"));
    assert!(p.greedy(STEPS).unwrap_err().contains("cycle"));
    p.parts[0].inputs.clear();
    p.parts[0].kind = "metres".into();
    assert!(s.solve(&p, STEPS).is_err());
}

#[test]
fn invalidation_follows_data_flow_and_constraints_but_keeps_the_other_branch() {
    let mut p = bits(5);
    wire(&mut p, 0, 1);
    wire(&mut p, 2, 3);
    p.forbidden.push(vec![(1, 0), (2, 0)]);
    let mut s = Session::default();
    let original = s.solve(&p, STEPS).unwrap();
    let evidence = original.evidence().unwrap().unwrap();
    assert_eq!(original.work.components, 4);
    let same = s.solve(&p, STEPS).unwrap();
    assert_eq!((same.work.reused, same.work.search_steps), (4, 0));
    assert_eq!(same.work.greedy_steps, 0);
    assert!(same.verify(&p, STEPS));
    p.revision += 1;
    p.parts[0].revision += 1;
    assert_eq!(s.solve(&p, STEPS).unwrap().work.reused, 1);
    assert!(!original.verify(&p, STEPS));
    // Same revision, different contents. Compare the readset, not just counters.
    p.parts[0].options[0].cost = 9;
    let revised = s.solve(&p, STEPS).unwrap();
    assert_eq!(revised.work.reused, 1);
    assert_eq!(revised.plan.as_ref().unwrap().selected[0], 1);
    assert!(revised.verify(&p, STEPS));
    p.forbidden.clear();
    let split = s.solve(&p, STEPS).unwrap();
    assert_eq!((split.work.components, split.work.reused), (5, 2));
    assert!(split.verify(&p, STEPS));
    p.id = "another_owner".into();
    assert_eq!(s.solve(&p, STEPS).unwrap().work.reused, 0);
    assert_eq!(original.evidence().unwrap().unwrap(), evidence);
    assert!(original.verify(original.snapshot(), STEPS));
    let mut forged = original.clone();
    forged.plan.as_mut().unwrap().cost += 1;
    assert!(!forged.verify(original.snapshot(), STEPS));
}

#[test]
fn no_cross_revision_acknowledgement_between_readers() {
    let mut p = parity();
    p.observations = vec![observe(0, 0), observe(1, 1)];
    let mut other = p.clone();
    other.observations[0] = observe(0, 1);
    // Two pure computations. No persistence or effect API.
    let run = |p: &Problem| Session::default().solve(p, STEPS).unwrap();
    let (a, b) = std::thread::scope(|scope| {
        let first = scope.spawn(|| run(&p));
        let second = run(&other);
        (first.join().unwrap(), second)
    });
    assert_ne!(a.conclusion, b.conclusion);
    assert!(!a.verify(&other, STEPS) && !b.verify(&p, STEPS));
    assert!(a.verify(&p, STEPS) && b.verify(&other, STEPS));
}

#[test]
fn input_rejection_does_not_replace_a_good_snapshot() {
    let mut s = Session::default();
    let p = parity();
    s.solve(&p, STEPS).unwrap();
    for i in 0..7 {
        let mut bad = p.clone();
        match i {
            0 => bad.parts[1].id = bad.parts[0].id.clone(),
            1 => bad.forbidden.push(vec![(0, 0), (0, 1)]),
            2 => bad.forbidden.push(vec![(1, 2)]),
            3 => bad.observations = vec![observe(1, 0), observe(1, 1)],
            4 => bad.probes[0].outcomes.clear(),
            5 => bad.parts[0].options.clear(),
            _ => bad.parts[1].options[1].tool.clear(),
        }
        assert!(s.solve(&bad, STEPS).is_err());
    }
    assert_eq!(s.solve(&p, STEPS).unwrap().work.reused, 1);
}

#[test]
fn exhaustion_separates_a_valid_plan_from_its_bound_and_projection() {
    let mut p = bits(3);
    for (part, price) in p.parts.iter_mut().zip([1, 3, 7]) {
        part.options[1].cost = price;
    }
    p.forbidden.push(vec![(0, 0), (1, 0), (2, 0)]);
    let run = |steps| Session::default().solve(&p, steps).unwrap();
    let empty = run(0);
    assert!(empty.plan.is_none() && empty.proof().is_none());
    let partial = run(2);
    assert_eq!(partial.conclusion, Conclusion::Unknown);
    let plan = partial.plan.unwrap();
    assert_eq!((plan.lower_bound, plan.cost, plan.optimal), (0, 1, false));
    let full = run(STEPS).plan.unwrap();
    assert_eq!((full.lower_bound, full.cost, full.optimal), (1, 1, true));
    for steps in 1..=512 {
        let r = run(steps);
        assert!(r.work.greedy_steps <= steps / 16);
        assert!(r.work.greedy_steps + r.work.search_steps <= steps / 2);
        assert!(r.work.proof_steps <= steps - steps / 2 && r.work.checks <= steps);
        assert!(matches!(
            r.conclusion,
            Conclusion::Unknown | Conclusion::Ambiguous { .. }
        ));
    }
}

#[test]
fn a_warm_bound_replays_cold_without_promoting_an_unsettled_answer() {
    let mut p = bits(24);
    for i in (0..24).step_by(3) {
        p.forbidden.push(vec![(i, 0), (i + 1, 0), (i + 2, 0)]);
        p.parts[i + 1].options[1].cost = 3;
        p.parts[i + 2].options[1].cost = 7;
    }
    let mut s = Session::default();
    let first = s.solve(&p, 512).unwrap();
    let repeated = s.solve(&p, 512).unwrap();
    assert!(repeated.work.reused > 0);
    assert!(!first.plan.as_ref().unwrap().optimal);
    assert!(repeated.plan.as_ref().unwrap().optimal);
    assert_eq!(repeated.conclusion, Conclusion::Unknown);
    assert!(!repeated.verify(&p, 512));
    assert!(repeated.verify(&p, STEPS));
    let mut forged = repeated;
    forged.conclusion = Conclusion::Certain("0".into());
    assert!(!forged.verify(&p, STEPS));
}

#[test]
fn active_measurements_remain_provisional_even_after_calibration() {
    // Beta(1,1) smoothing, on a separate synthetic fit split. The source
    // reports a bit correctly 7/8 times. On the shifted holdout it is wrong
    // twice. Never feed holdout labels into the optimizer.
    let fit = [true, true, true, true, true, true, true, false];
    let probability = (1 + fit.iter().filter(|v| **v).count()) as f64 / (fit.len() + 2) as f64;
    let penalty = (100. * probability) as u32;
    let target = [0, 1, 1, 0];
    let readings = ["off", "on", "off", "on"];
    let mut brier = 0.;
    let mut accurate = 0;
    for (i, reading) in readings.into_iter().enumerate() {
        let mut p = parity();
        let mut session = Session::default();
        let first = session.solve(&p, STEPS).unwrap();
        let Conclusion::Ambiguous { next: Some(id), .. } = first.conclusion else {
            panic!()
        };
        let test = p.probes.iter().find(|t| t.id == id).unwrap();
        let rejects = p.parts[p.target]
            .options
            .iter()
            .enumerate()
            .filter_map(|(j, o)| (test.outcomes[&o.value] != reading).then_some((p.target, j)))
            .collect();
        p.revision += 1;
        p.observations.push(Observation {
            id: format!("sample_{i}"),
            revision: p.revision,
            standing: Standing::Assumed(penalty),
            rejects,
        });
        p.probes.clear();
        let r = session.solve(&p, STEPS).unwrap();
        assert!(matches!(
            r.conclusion,
            Conclusion::Ambiguous { next: None, .. }
        ));
        let prediction = r.plan.unwrap().selected[p.target];
        assert_eq!(prediction, usize::from(reading == "on"));
        let hit = prediction == target[i];
        accurate += usize::from(hit);
        brier += (probability - f64::from(u8::from(hit))).powi(2);
    }
    assert_eq!(accurate, 2);
    assert!((brier / 4. - 0.34).abs() < 1e-12);
}

#[test]
fn greedy_keeps_a_completed_trial_across_interruptions() {
    // Staying at A1 costs 4 twice. Switching to A0 costs only 5.
    let mut p = bits(3);
    p.parts[0].options.swap(0, 1);
    p.parts[0].options[0].cost = 5;
    for i in [1, 2] {
        p.parts[i].options[1].cost = 4;
        p.forbidden.push(vec![(0, 1), (i, 0)]);
    }
    // Six costs and four literals suffice for the old prefix.
    let mut previous = u64::MAX;
    for steps in 0..=200 {
        let g = p.greedy(steps).unwrap();
        assert!(g.steps <= steps);
        match g.cost {
            None => assert!(steps < 10 && g.selected.is_none() && g.exhausted),
            Some(cost) => {
                assert!(cost <= previous);
                previous = cost;
                let picks = g.selected.unwrap();
                assert!(matches!(
                    (cost, picks.as_slice()),
                    (8, [1, 1, 1]) | (5, [0, 0, 0])
                ));
            }
        }
    }
    assert_eq!(p.greedy(10).unwrap().cost, Some(8));
    // The first complete A0 witness must survive when a subsequent
    // sibling runs out of credit. Its exact arrival depends on pruning.
    let interrupted = (10..=44)
        .map(|steps| p.greedy(steps).unwrap())
        .find(|g| g.exhausted && g.cost == Some(5))
        .expect("an interrupted call must retain the improved witness");
    assert_eq!(interrupted.selected.unwrap(), [0, 0, 0]);
    assert_eq!(p.greedy(44).unwrap().cost, Some(5));
}

#[test]
fn greedy_shares_a_repair_across_overlapping_triples() {
    let mut p = bits(5);
    for (part, price) in p.parts.iter_mut().zip([5, 4, 4, 4, 4]) {
        part.options[1].cost = price;
    }
    p.forbidden = vec![vec![(0, 0), (1, 0), (2, 0)], vec![(0, 0), (3, 0), (4, 0)]];
    let prefix = p.greedy(16).unwrap();
    assert!(prefix.exhausted);
    assert_eq!(prefix.cost, Some(8));
    let g = p.greedy(STEPS).unwrap();
    assert_eq!(g.selected.unwrap(), [1, 0, 0, 0, 0]);
    assert_eq!(g.cost, Some(5));
    let report = Session::default().solve(&p, STEPS).unwrap();
    assert!(report.work.greedy_steps > 0 && report.work.greedy_steps <= STEPS / 16);
    assert_eq!(report.plan.as_ref().unwrap().cost, 5);
    assert!(matches!(report.conclusion, Conclusion::Ambiguous { .. }));
    assert!(report.verify(&p, STEPS));
    p.observations = vec![observe(1, 0), observe(2, 0)];
    assert_eq!(p.greedy(STEPS).unwrap().cost, Some(5));
    p.observations.push(observe(0, 0));
    let blocked = p.greedy(STEPS).unwrap();
    assert!(!blocked.exhausted && blocked.selected.is_none() && blocked.cost.is_none());
}

#[test]
fn greedy_preserves_the_top_domain_bit_and_wide_empirical_costs() {
    let mut p = bits(2);
    p.parts[0].options = (0..32)
        .map(|j| Variant {
            tool: format!("option_{j}"),
            value: j.to_string(),
            cost: u32::MAX,
        })
        .collect();
    p.forbidden = (0..31).map(|j| vec![(0, j), (1, 0)]).collect();
    p.observations = vec![
        observe(1, 0),
        Observation {
            id: "measurement".into(),
            revision: 1,
            standing: Standing::Assumed(u32::MAX),
            rejects: vec![(0, 31)],
        },
    ];
    let g = p.greedy(STEPS).unwrap();
    assert_eq!(g.selected.unwrap(), [31, 0]);
    assert_eq!(g.cost, Some(2 * u64::from(u32::MAX)));
    let extra = p.parts[1].options[0].clone();
    p.parts[0].options.push(extra);
    assert!(p.greedy(STEPS).is_err());
}

#[test]
fn adaptive_greedy_skips_trials_only_when_the_price_is_settled() {
    // The two forbidden tuples share a variable, but the prefix already
    // attains the sum of all individual minima.
    let mut p = bits(3);
    p.forbidden = vec![vec![(0, 1), (1, 0)], vec![(0, 1), (2, 0)]];
    let direct = p.greedy(STEPS).unwrap();
    assert_eq!((direct.cost, direct.steps), (Some(0), 10));
    assert_eq!((direct.trials, direct.probes, direct.repairs), (0, 0, 0));

    // A changed input under the same id and revision makes both rows
    // active. The complete first split suffices to rule out a better cost.
    p.parts[0].options[0].cost = 6;
    for i in [1, 2] {
        p.parts[i].options[1].cost = 4;
    }
    let split = p.greedy(STEPS).unwrap();
    assert_eq!(split.cost, Some(6));
    assert_eq!((split.trials, split.probes, split.repairs), (2, 0, 0));
}

#[test]
fn disjoint_supports_need_only_the_price_and_tuple_scans() {
    let mut p = bits(6);
    p.parts[0].scale = 9;
    p.parts[0].options[0].cost = 2;
    let independent = p.greedy(12).unwrap();
    assert_eq!(independent.selected.unwrap(), [1, 0, 0, 0, 0, 0]);
    assert_eq!((independent.cost, independent.steps), (Some(1), 12));
    assert!(p.greedy(11).unwrap().selected.is_none());
    p.parts[0].options[0].cost = 0;
    p.forbidden = vec![
        vec![(3, 0)],
        vec![(2, 0), (0, 0), (1, 0)],
        vec![(5, 0), (4, 0)],
    ];
    p.parts[0].options.truncate(1);
    p.parts[1].options[1].cost = 9;
    p.parts[5].options[1].cost = 8;
    let short = p.greedy(16).unwrap();
    assert!(short.exhausted && short.cost.is_none());
    let exact = p.greedy(17).unwrap();
    assert_eq!(exact.selected.unwrap(), [0, 0, 1, 1, 1, 0]);
    assert_eq!((exact.cost, exact.trials, exact.steps), (Some(3), 0, 17));
    p.parts[3].options.truncate(1);
    let blocked = p.greedy(STEPS).unwrap();
    assert!(blocked.selected.is_none() && !blocked.exhausted);
}

#[test]
fn tuple_uniqueness_and_firm_exclusions_are_checked_independently() {
    let mut p = bits(2);
    p.forbidden = vec![vec![(0, 0), (0, 1)]];
    assert!(p.greedy(0).is_err());
    p.forbidden = vec![vec![(0, 1)], vec![(0, 1)]];
    p.observations = vec![observe(0, 0)];
    let result = p.greedy(STEPS).unwrap();
    assert_eq!((result.cost, result.steps), (Some(0), 5));
    p.observations[0].rejects.push((0, 1));
    assert!(p.greedy(STEPS).is_err());
    p.observations[0].rejects[1] = (0, 0);
    assert!(p.greedy(STEPS).unwrap().selected.is_none());
    p.observations[0].rejects[1] = (0, 32);
    assert!(p.greedy(STEPS).is_err());
}

// A shared producer is optional via its inactive value. Each consumer
// can use a private implementation or require the same activation.
fn consumer(id: &str, reversed: bool) -> Problem {
    let mut p = bits(2);
    p.id = format!("scope_{id}");
    let d = usize::from(reversed);
    let i = 1 - d;
    p.target = d;
    p.parts[d].id = "dependency".into();
    p.parts[d].scale = 0;
    p.parts[d].options[1].cost = 6;
    p.parts[i].id = id.into();
    p.parts[i].scale = 2;
    p.parts[i].options[0].cost = 4;
    p.parts[i].options[1].cost = 0;
    for part in &mut p.parts {
        for option in &mut part.options {
            option.tool = format!("{}_{}", part.id, option.value);
        }
    }
    wire(&mut p, d, i);
    p.forbidden = vec![vec![(d, 0), (i, 1)]];
    p.observations.push(Observation {
        id: "meter".into(),
        revision: 1,
        standing: Standing::Assumed(1),
        rejects: vec![(d, 1)],
    });
    p
}

#[test]
fn shared_activation_changes_both_local_optima_and_is_paid_once() {
    let mut fragments = [consumer("a", false), consumer("b", true)];
    for fragment in &fragments {
        let local = Session::default().solve(fragment, STEPS).unwrap();
        let plan = local.plan.unwrap();
        assert_eq!((plan.cost, plan.selected), (4, vec![0, 0]));
    }
    let mut session = Session::default();
    let first = session
        .compose(&fragments, STEPS, Strategy::Cooperative)
        .unwrap();
    let joint = first.report();
    let p = joint.snapshot();
    assert_eq!((p.parts.len(), p.observations.len()), (3, 1));
    let plan = joint.plan.as_ref().unwrap();
    assert_eq!((plan.cost, plan.lower_bound), (7, 7));
    assert_eq!(plan.order[0], 0);
    assert_eq!(plan.order.len(), 3);
    assert!(matches!(joint.conclusion, Conclusion::Ambiguous { .. }));
    assert!(first.verify(&fragments, STEPS));
    assert_eq!(first.selected(0).unwrap(), [1, 1]);
    assert_eq!(first.selected(1).unwrap(), [1, 1]);
    assert!(first.selected(2).is_none());
    // Change the empirical price at the same revision. The projection
    // remains open and the old report still verifies its own inputs.
    for f in &mut fragments {
        f.observations[0].standing = Standing::Assumed(3);
    }
    let next = session
        .compose(&fragments, STEPS, Strategy::Cooperative)
        .unwrap();
    assert_eq!(next.report().plan.as_ref().unwrap().cost, 8);
    assert_eq!(next.report().conclusion, joint.conclusion);
    assert_eq!(next.report().work.reused, 0);
    assert!(!first.verify(&fragments, STEPS));
    assert!(first.verify(first.sources(), STEPS));
    assert!(next.verify(&fragments, STEPS));
    // A changed lens identity invalidates the assembly even when its
    // remapped constraints are indistinguishable from the originals.
    fragments[1].revision += 1;
    assert!(!next.verify(&fragments, STEPS));
    let empty = session
        .compose(&fragments, 0, Strategy::Cooperative)
        .unwrap();
    assert!(empty.verify(&fragments, 0));
    assert_eq!(empty.report().conclusion, Conclusion::Unknown);
    assert!(empty.selected(0).is_none());
}

#[test]
fn shared_ports_are_remapped_and_conflicting_revisions_are_rejected() {
    let a = consumer("a", false);
    let mut b = consumer("a", true);
    b.id = "other".into();
    // The local argument name is significant, the local rank is not.
    let mut port = b.parts[0].inputs.pop_first().unwrap().1;
    port.part = 1;
    b.parts[0].inputs.insert("in_0".into(), port);
    let compose = |b| Session::default().compose(&[a.clone(), b], STEPS, Strategy::Cooperative);
    let valid = compose(b.clone()).unwrap();
    assert_eq!(valid.report().snapshot().parts.len(), 2);
    assert_eq!(valid.report().snapshot().forbidden.len(), 1);
    assert!(valid.verify(valid.sources(), STEPS));
    assert!(compose(a.clone()).is_err());
    let mut other = b.clone();
    other.parts[1].revision += 1;
    assert!(compose(other).is_err());
    other = b.clone();
    other.parts[1].scale += 1;
    assert!(compose(other).is_err());
    other = b.clone();
    other.parts[0].options[1].value = "stale".into();
    assert!(compose(other).is_err());
    other = b.clone();
    other.observations[0].revision += 1;
    assert!(compose(other).is_err());
    other = b;
    other.forbidden[0][0].0 = 2;
    assert!(compose(other).is_err());
    assert!(
        Session::default()
            .compose(&[], STEPS, Strategy::Cooperative)
            .is_err()
    );
}

#[test]
fn a_new_scale_reopens_only_the_coupling_and_its_consumers() {
    let mut p = bits(5);
    p.forbidden = vec![vec![(0, 0), (1, 0)]];
    wire(&mut p, 1, 2);
    wire(&mut p, 2, 3);
    let mut cache = Session::default();
    let a = cache.solve_with(&p, STEPS, Strategy::Cooperative).unwrap();
    assert_eq!(a.work.components, 4);
    let warm = cache.solve_with(&p, STEPS, Strategy::Exact).unwrap();
    assert_eq!(warm.work.reused, 4);
    assert_eq!(warm.work.greedy_steps, 0);
    p.parts[0].scale = 7;
    let b = cache.solve_with(&p, STEPS, Strategy::Cooperative).unwrap();
    assert_eq!(b.work.reused, 1);
    assert!(b.verify(&p, STEPS));
    assert!(!a.verify(&p, STEPS));
    assert!(a.verify(a.snapshot(), STEPS));
    p.forbidden.push(vec![(0, 1), (3, 0), (4, 0)]);
    let joined = cache.solve_with(&p, STEPS, Strategy::Cooperative).unwrap();
    assert_eq!(joined.work.reused, 0);
    p.forbidden.pop();
    let split = cache.solve_with(&p, STEPS, Strategy::Cooperative).unwrap();
    assert_eq!(split.work.reused, 0);
    assert_eq!(split.plan, b.plan);
    assert!(joined.verify(joined.snapshot(), STEPS));
}

#[test]
fn price_sharing_requires_capacity_on_every_alternative() {
    let mut p = bits(3);
    p.forbidden = vec![vec![(0, 0), (1, 0)], vec![(0, 0), (2, 0)]];
    p.parts[0].options[1].cost = 2;
    let proof = Packing {
        minimum: 0,
        charges: p.forbidden.iter().cloned().map(|t| (t, 1)).collect(),
    };
    assert!(proof.proves(&p, 2));
    p.parts[0].options.push(Variant {
        tool: "cheap".into(),
        value: "1".into(),
        cost: 1,
    });
    assert!(!proof.proves(&p, 2));
    p.observations.push(Observation {
        id: "price".into(),
        revision: 0,
        standing: Standing::Assumed(1),
        rejects: vec![(0, 2)],
    });
    assert!(proof.proves(&p, 2));
    p.forbidden.pop();
    assert!(!proof.proves(&p, 2));
    let p = bits(1);
    let mut r = Session::default()
        .solve_with(&p, 1, Strategy::Cooperative)
        .unwrap();
    r.plan.as_mut().unwrap().packing = Some(Packing {
        minimum: 0,
        charges: vec![],
    });
    assert!(!r.verify(&p, 1));
}
