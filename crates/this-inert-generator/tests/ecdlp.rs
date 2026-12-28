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
