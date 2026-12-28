//! The instances of the `ecdlp` example are what its tables say they are: a bit
//! size is one curve and one planted secret on every machine, the secret is the
//! smallest one reaching `Q`, and the solver recovers it — checked on the curve,
//! not on the clauses alone.
#[path = "../examples/ecdlp/curve.rs"]
mod curve;

use this_inert_generator::cdcl_open::{
    Branching, Budget, Options, Witness, model_satisfies, solve, solve_by_turns,
};

const AMPLE: Budget = Budget {
    conflicts: 2_000_000,
    decisions: 50_000_000,
    propagations: 2_000_000_000,
    steps: 20_000_000_000,
};

/// The smoke instances as first generated. A change here is a change of every
/// published table.
const SMOKE: [(usize, u128, u128, usize, usize); 2] = [
    // bits, p, planted k, vars, clauses
    (12, 4093, 2937, 2173, 8691),
    (16, 65521, 60611, 11659, 46635),
];

#[test]
fn a_size_is_one_instance() {
    for (bits, p, k, vars, clauses) in SMOKE {
        let instance = curve::instance(bits);
        assert_eq!((instance.p, instance.k), (p, k), "{bits} bits");
        // The planted secret reaches Q, and no smaller one does.
        assert_eq!(
            curve::mul(p, instance.a, k, Some(instance.base)),
            Some(instance.q)
        );
        assert_eq!(curve::smallest_k(&instance), Some(k));
        let formula = curve::formula(&instance);
        assert_eq!(
            (formula.vars, formula.clauses.len()),
            (vars, clauses),
            "{bits} bits"
        );
    }
}

#[test]
fn the_solver_recovers_the_secret() {
    for (bits, ..) in SMOKE {
        let instance = curve::instance(bits);
        let formula = curve::formula(&instance);
        for branching in [Branching::Activity, Branching::Lookahead { width: 16 }] {
            let options = Options {
                branching,
                ..Options::default()
            };
            for attempt in [
                solve(formula.vars, &formula.clauses, AMPLE, options).unwrap(),
                solve_by_turns(formula.vars, &formula.clauses, AMPLE, options).unwrap(),
            ] {
                let Witness::Model(model) = &attempt.witness else {
                    panic!("{bits} bits, {branching:?}: not solved");
                };
                assert!(model_satisfies(&formula.clauses, &[], model));
                let k = formula.read_k(model);
                assert_eq!(k, instance.k, "{bits} bits, {branching:?}");
                assert_eq!(
                    curve::mul(instance.p, instance.a, k, Some(instance.base)),
                    Some(instance.q)
                );
            }
        }
    }
}

#[test]
fn curve_arithmetic_edge_cases() {
    let instance = curve::instance(12);
    let (p, a, base) = (instance.p, instance.a, Some(instance.base));
    // k = 0 is infinity, k = 1 is the base point, and infinity is neutral.
    assert_eq!(curve::mul(p, a, 0, base), None);
    assert_eq!(curve::mul(p, a, 1, base), base);
    assert_eq!(curve::add(p, a, None, base), base);
    assert_eq!(curve::add(p, a, base, None), base);
    assert_eq!(curve::add(p, a, None, None), None);
    // P + (-P) is infinity; doubling by add and by mul agree.
    let neg = (instance.base.0, (p - instance.base.1) % p);
    assert_eq!(curve::add(p, a, base, Some(neg)), None);
    assert_eq!(curve::add(p, a, base, base), curve::mul(p, a, 2, base));
    // Double-and-add agrees with repeated addition for small k, checked
    // without the solver: this is the independent kP = Q verification path.
    let mut acc = None;
    for k in 0..50u128 {
        assert_eq!(curve::mul(p, a, k, base), acc, "k={k}");
        acc = curve::add(p, a, acc, base);
    }
    // Every multiple lies on the curve y^2 = x^3 + x + b for the instance's b,
    // recovered from the base point.
    let (x, y) = instance.base;
    let b = (y * y % p + 2 * p - x * x % p * x % p - a * x % p) % p;
    for k in 1..200u128 {
        if let Some((x, y)) = curve::mul(p, a, k, base) {
            assert_eq!(
                y * y % p,
                (x * x % p * x % p + a * x + b) % p,
                "k={k} off the curve"
            );
        }
    }
}

#[test]
fn smallest_k_sees_through_small_order() {
    // A planted secret is only meaningful if no smaller one reaches Q. Build
    // an instance whose Q is reached by a small k, and check smallest_k
    // reports that small k — the rejection the generator relies on.
    let mut instance = curve::instance(12);
    instance.q = curve::mul(instance.p, instance.a, 3, Some(instance.base)).unwrap();
    assert_eq!(curve::smallest_k(&instance), Some(3));
    // Q = P means k = 1, whatever was planted.
    instance.q = instance.base;
    assert_eq!(curve::smallest_k(&instance), Some(1));
}

#[test]
fn every_smoke_secret_is_independently_verified() {
    // The k each rule recovers is rechecked by direct scalar multiplication,
    // sharing nothing with the clauses: kP must equal Q on the curve.
    for (bits, ..) in SMOKE {
        let instance = curve::instance(bits);
        let formula = curve::formula(&instance);
        let attempt = solve_by_turns(
            formula.vars,
            &formula.clauses,
            AMPLE,
            Options {
                branching: Branching::Lookahead { width: 16 },
                ..Options::default()
            },
        )
        .unwrap();
        let Witness::Model(model) = &attempt.witness else {
            panic!("{bits} bits: not solved");
        };
        let k = formula.read_k(model);
        assert_eq!(
            curve::mul(instance.p, instance.a, k, Some(instance.base)),
            Some(instance.q),
            "{bits} bits: kP != Q"
        );
        assert_eq!(k, instance.k);
    }
}
