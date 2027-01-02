use this_inert_generator::descent::composition::{Conclusion, Session};
use this_physics::opera::{Campaign, Reading::*, problem};

const STEPS: u64 = 1_000_000;

#[test]
fn signed_advance_and_uncertainty_match_published_inputs() {
    // Decimal oracle from the independent calculation in the science map.
    for (reading, advance, score) in [
        (Opera2011, 60.7, 5.9993),
        (Opera2012, 0.6, 0.1982),
        (Lvd2012, -0.9, -0.2764),
        (LvdRecalibrated, 0.3, 0.0921),
    ] {
        assert_eq!(reading.advance_ns(), advance);
        assert!((reading.residual_to_zero() - score).abs() < 0.00005);
    }
}

#[test]
fn audit_and_replication_change_rank_without_proving_a_law() {
    let mut session = Session::default();
    let initial = problem(Campaign::Initial);
    let revised = problem(Campaign::Revised);
    let open = |next| Conclusion::Ambiguous {
        values: vec![
            "initial_timing_offset".into(),
            "near_zero".into(),
            "persistent_advance".into(),
        ],
        next,
    };

    let first = session.solve(&initial, STEPS).unwrap();
    assert!(first.verify(&initial, STEPS));
    assert_eq!(
        first.conclusion,
        open(Some("audit_clock_and_repeat_with_another_detector".into()))
    );
    assert_eq!(initial.observations[0].rejects, [(0, 0)]);
    assert_eq!(first.plan.as_ref().unwrap().selected[0], 1);

    assert_eq!(revised.observations.len(), 3);
    assert_eq!(revised.observations[0], initial.observations[0]);
    assert!(revised.observations[2].id.contains("note added in proof"));
    assert!(
        revised.observations[1..]
            .iter()
            .all(|o| o.rejects == [(1, 1)])
    );
    let second = session.solve(&revised, STEPS).unwrap();
    assert!(second.verify(&revised, STEPS));
    assert_eq!(second.conclusion, open(None));
    let plan = second.plan.unwrap();
    assert!(plan.optimal);
    assert_eq!(plan.selected, [1, 0, 2]);
    assert_eq!(plan.order, [0, 1, 2]);
    assert!(!first.verify(&revised, STEPS));
    assert!(first.verify(&initial, STEPS));
    let exhausted = session.solve(&revised, 0).unwrap();
    assert_eq!(exhausted.conclusion, Conclusion::Unknown);
    assert!(exhausted.plan.is_none());
}

#[test]
fn the_two_explanations_tied_in_2011_diverge_under_controls() {
    // Ask the native solver for the conditional optimum of each pattern.
    let costs = |campaign| {
        [0, 1, 2].map(|keep| {
            let mut p = problem(campaign);
            for other in 0..3 {
                if other != keep {
                    p.forbidden.push(vec![(p.target, other)]);
                }
            }
            let report = Session::default().solve(&p, STEPS).unwrap();
            assert!(report.verify(&p, STEPS));
            let plan = report.plan.unwrap();
            assert!(plan.optimal);
            plan.cost
        })
    };
    // Three unit costs plus one penalty per discrepant reading.
    assert_eq!(costs(Campaign::Initial), [4, 3, 3]);
    assert_eq!(costs(Campaign::Revised), [4, 5, 3]);
}
