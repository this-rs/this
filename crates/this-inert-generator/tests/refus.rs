//! Additional checks for the two changed error returns absent from the initial LCOV run.
use this_inert_generator::{
    Action, AtomicUnit, Job, Refusal, Spec, commit_compact_with, commit_with, generate,
    generate_compact, tick_observe,
};

fn single() -> Spec {
    Spec {
        revision: 3,
        capacities: [("port".into(), 1)].into(),
        jobs: vec![Job {
            id: "job".into(),
            port: "port".into(),
            arrival: 0,
            duration: 1,
            reward: 1,
        }],
        horizon: 2,
    }
}

#[test]
fn more_actions_than_jobs_are_rejected() {
    let a = Action {
        job: "job".into(),
        start: 0,
    };
    let b = Action {
        start: 1,
        ..a.clone()
    };
    let spec = single();
    assert!(tick_observe(&spec, std::slice::from_ref(&a)).is_ok());
    assert!(tick_observe(&spec, std::slice::from_ref(&b)).is_ok());
    assert_eq!(tick_observe(&spec, &[a, b]), Err(Refusal::IllegalAction));
}

#[test]
fn invalid_spec_precedes_staleness_and_never_invokes_an_observer() {
    let mut s = single();
    let plan = generate(&s).unwrap();
    let compact = generate_compact(&s).unwrap();
    let mut state = AtomicUnit {
        revision: s.revision,
        receipts: vec![],
    };
    s.capacities.insert("é".repeat(33), 1);
    let fail = |_: &Spec, _: &[Action]| panic!("invalid spec reached observer");
    assert_eq!(
        commit_with(&s, &plan, &mut state, fail),
        Err(Refusal::InvalidSpec)
    );
    assert_eq!(
        commit_compact_with(&s, &compact, &mut state, fail),
        Err(Refusal::InvalidSpec)
    );
    assert_eq!(state.revision, 3);
    assert!(state.receipts.is_empty());
}
