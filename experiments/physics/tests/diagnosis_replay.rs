use this_physics::{
    Limits, Request, Session, State, diagnosis::Datum, registry::Observable, relativity::Separation,
};

const STEPS: u64 = 1_000_000;

fn inputs() -> (Request, Datum, Datum) {
    let request = Request {
        state: State::Clock(Separation { ct: 5., x: 3. }),
        tolerance: 1e-8,
        max_cost: 4,
    };
    let reference = Datum {
        source: 1,
        revision: 1,
        observable: Observable::ProperLengthMetres,
        value: 4.,
        radius: 0.,
    };
    let measurement = Datum {
        source: 2,
        value: 4.2,
        radius: 0.01,
        ..reference
    };
    (request, reference, measurement)
}

#[test]
fn current_readings_and_exposed_fields_must_both_match_the_proof() {
    let (request, reference, measurement) = inputs();
    let receipt = request.solve(&mut Session::default(), STEPS).unwrap();
    let mut d = receipt
        .diagnose(reference, measurement, Limits::QUICK)
        .unwrap();
    assert!(d.verify(request, reference, measurement, STEPS, Limits::QUICK));
    let revised = Datum {
        revision: 2,
        ..measurement
    };
    assert!(!d.verify(request, reference, revised, STEPS, Limits::QUICK));
    d.measurement = revised;
    assert!(d.answer.matches_theory(&d.theory));
    assert!(!d.verify(request, reference, measurement, STEPS, Limits::QUICK));
    assert!(!d.verify(request, reference, revised, STEPS, Limits::QUICK));
    d.measurement = measurement;
    d.reference.radius = -0.;
    assert_eq!(d.reference, reference);
    assert!(!d.verify(request, reference, measurement, STEPS, Limits::QUICK));
    d.reference = reference;
    d.reference.source += 10;
    assert!(!d.verify(request, d.reference, measurement, STEPS, Limits::QUICK));
    d.reference = reference;
    d.measurement.value += 0.1;
    assert!(!d.verify(request, reference, d.measurement, STEPS, Limits::QUICK));
}

#[test]
fn replay_checks_the_physical_receipt_the_theory_and_the_full_native_answer() {
    let (request, reference, measurement) = inputs();
    let mut session = Session::default();
    let receipt = request.solve(&mut session, STEPS).unwrap();
    let changed = Request {
        max_cost: 5,
        ..request
    };
    let replacement = changed.solve(&mut session, STEPS).unwrap();
    assert_eq!(receipt.prediction(), replacement.prediction());
    let mut d = receipt
        .diagnose(reference, measurement, Limits::QUICK)
        .unwrap();
    assert!(!d.verify(request, reference, measurement, STEPS - 1, Limits::QUICK));
    assert!(!d.verify(changed, reference, measurement, STEPS, Limits::QUICK));
    d.receipt = &replacement;
    assert!(!d.verify(changed, reference, measurement, STEPS, Limits::QUICK));
    d.receipt = &receipt;
    let mut cut = Limits::QUICK;
    cut.search.steps = 0;
    cut.checks = 0;
    assert!(!d.verify(request, reference, measurement, STEPS, cut));
    let interrupted = receipt.diagnose(reference, measurement, cut).unwrap();
    assert!(interrupted.verify(request, reference, measurement, STEPS, cut));
    assert!(interrupted.answer.matches_theory(&d.theory));
    let original = std::mem::replace(&mut d.answer, interrupted.answer);
    assert!(!d.verify(request, reference, measurement, STEPS, Limits::QUICK));
    d.answer = original;
    assert!(d.verify(request, reference, measurement, STEPS, Limits::QUICK));
    d.theory.claim("unrelated_claim").unwrap();
    assert!(!d.verify(request, reference, measurement, STEPS, Limits::QUICK));
}

#[test]
fn the_diagnostic_uses_a_closed_theory() {
    let (request, reference, measurement) = inputs();
    let receipt = request.solve(&mut Session::default(), STEPS).unwrap();
    let mut diagnostic = receipt
        .diagnose(reference, measurement, Limits::QUICK)
        .unwrap();
    assert!(diagnostic.verify(request, reference, measurement, STEPS, Limits::QUICK));
    let premise = diagnostic.theory.claim("oracle_source_1_1").unwrap();
    diagnostic.theory.named_elsewhere(premise).unwrap();
    // Positional references still match, but the read boundary changed.
    assert!(diagnostic.answer.matches_theory(&diagnostic.theory));
    assert!(!diagnostic.verify(request, reference, measurement, STEPS, Limits::QUICK));
}
