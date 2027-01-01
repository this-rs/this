//! Host-side example: a checked algebraic receipt is admitted as a fact
//! about the exact supplied model only; a refusal leaves the claim open.
use this_inert_generator::integral_duality::{self, Comparison, Matrix, Refusal};
use this_inert_generator::resolve::{Limits, Query, Theory, Verdict};

fn witness() -> Comparison {
    let identity: Matrix = [[1, 0], [0, 1]];
    Comparison {
        x: identity,
        x_inv: identity,
        y: [[1, 1], [0, 1]],
        y_inv: [[1, -1], [0, 1]],
        transport: [[1, -1], [0, 1]],
        transport_inv: [[1, 1], [0, 1]],
    }
}

fn evaluate(w: &Comparison) -> Verdict {
    let mut theory = Theory::new();
    let admitted = theory.claim("exact-integral-comparison-verified").unwrap();
    let consequence = theory.claim("chosen-models-are-isomorphic").unwrap();
    theory.implies(admitted, consequence).unwrap();
    if let Ok(receipt) = integral_duality::verify(w, &[]) {
        assert!(receipt.matches(w, &[]));
        theory.known(admitted).unwrap();
    }
    let answer = theory.resolve(
        &Query {
            why: vec![consequence],
            consequences: false,
            ..Query::default()
        },
        Limits::QUICK,
    );
    assert!(answer.matches_theory(&theory));
    answer.reasons()[0].verdict
}

#[test]
fn verified_comparison_supports_exact_model_claim() {
    assert_eq!(evaluate(&witness()), Verdict::Follows);
}

#[test]
fn forged_comparison_stays_open() {
    let mut bad = witness();
    bad.transport = [[1, 0], [0, 1]];
    bad.transport_inv = bad.transport;
    assert_eq!(
        integral_duality::verify(&bad, &[]),
        Err(Refusal::IncompatibleForm)
    );
    assert_eq!(evaluate(&bad), Verdict::Open);
}
