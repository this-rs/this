//! The instances of the `ecdlp` example are what its tables say they are: a bit
//! size is one curve and one planted secret on every machine, the secret is the
//! smallest one reaching `Q`, and the solver recovers it — checked on the curve,
//! not on the clauses alone. The circuit encoding gets the same treatment at
//! its own scale: its baseline instances are pinned, and its smoke size is
//! solved by `activity`, twice, with identical counters.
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

/// The circuit baseline instances as first generated, from the same seeds as
/// the table ones. A change here is a change of the published baseline.
const CIRCUIT: [(usize, u128, u128, usize, usize); 3] = [
    // bits, p, planted k, vars, clauses
    (6, 61, 44, 8_851, 37_144),
    (7, 127, 81, 11_998, 49_990),
    (8, 251, 209, 19_900, 83_680),
];

#[test]
fn a_circuit_size_is_one_instance() {
    for (bits, p, k, vars, clauses) in CIRCUIT {
        let instance = curve::circuit_instance(bits);
        assert_eq!((instance.p, instance.k), (p, k), "{bits} bits");
        // The top bit is planted at 1, the path stays generic, and no
        // smaller secret reaches Q — by BSGS and by repeated addition.
        assert_eq!(k >> (bits - 1), 1, "{bits} bits");
        assert!(curve::path_generic(&instance), "{bits} bits");
        assert_eq!(
            curve::mul(p, instance.a, k, Some(instance.base)),
            Some(instance.q)
        );
        assert_eq!(curve::smallest_k(&instance), Some(k), "{bits} bits");
        assert_eq!(curve::brute_k(&instance), Some(k), "{bits} bits");
        let formula = curve::circuit_formula(&instance);
        assert_eq!(
            (formula.vars, formula.clauses.len()),
            (vars, clauses),
            "{bits} bits"
        );
    }
}

#[test]
fn the_circuit_smoke_is_solved_by_activity_deterministically() {
    // 6 bits is the circuit smoke size: the smallest baseline instance,
    // solved by activity alone. Same formula, same options, same counters —
    // the determinism the published table relies on.
    let instance = curve::circuit_instance(6);
    let formula = curve::circuit_formula(&instance);
    let options = Options {
        branching: Branching::Activity,
        ..Options::default()
    };
    let first = solve(formula.vars, &formula.clauses, AMPLE, options).unwrap();
    let second = solve(formula.vars, &formula.clauses, AMPLE, options).unwrap();
    assert_eq!(first.metrics, second.metrics);
    let Witness::Model(model) = &first.witness else {
        panic!("circuit smoke not solved by activity");
    };
    assert!(model_satisfies(&formula.clauses, &[], model));
    let k = formula.read_k(model);
    assert_eq!(k, instance.k);
    assert_eq!(
        curve::mul(instance.p, instance.a, k, Some(instance.base)),
        Some(instance.q),
        "kP != Q"
    );
}

#[test]
#[should_panic(expected = "generic double-and-add path")]
fn the_circuit_refuses_a_non_generic_path() {
    // The encoding has no case for the point at infinity, so a secret whose
    // double-and-add path meets it is refused, not encoded wrong.
    let mut instance = curve::circuit_instance(6);
    instance.k = (32..64)
        .find(|&k| {
            instance.k = k;
            !curve::path_generic(&instance)
        })
        .expect("some 6-bit secret takes a non-generic path");
    let _ = curve::circuit_formula(&instance);
}

#[test]
fn other_seeds_plant_other_valid_instances() {
    // Seed 0 is the historical instance; other seeds draw another secret the
    // same way, under the same rejections: smallest secret reaching Q,
    // generic double-and-add path, top bit planted. The multi-seed bench
    // stands on these being distinct, valid instances of the same size.
    for bits in [6, 7, 8] {
        let historical = curve::circuit_instance(bits);
        let seed0 = curve::circuit_instance_seeded(bits, 0);
        assert_eq!(
            (seed0.p, seed0.k, seed0.base, seed0.q),
            (historical.p, historical.k, historical.base, historical.q),
            "{bits} bits, seed 0"
        );
        let mut secrets = Vec::new();
        for seed in 0..5u64 {
            let instance = curve::circuit_instance_seeded(bits, seed);
            assert_eq!(instance.seed, seed);
            assert_eq!(instance.k >> (bits - 1), 1, "{bits} bits, seed {seed}");
            assert!(curve::path_generic(&instance), "{bits} bits, seed {seed}");
            assert_eq!(
                curve::mul(instance.p, instance.a, instance.k, Some(instance.base)),
                Some(instance.q),
                "{bits} bits, seed {seed}"
            );
            assert_eq!(
                curve::smallest_k(&instance),
                Some(instance.k),
                "{bits} bits, seed {seed}"
            );
            assert_eq!(
                curve::brute_k(&instance),
                Some(instance.k),
                "{bits} bits, seed {seed}"
            );
            secrets.push(instance.k);
        }
        secrets.sort_unstable();
        secrets.dedup();
        assert_eq!(secrets.len(), 5, "{bits} bits: five distinct secrets");
    }
    // The table encoding takes seeds too, seed 0 unchanged.
    let historical = curve::instance(12);
    let seed0 = curve::instance_seeded(12, 0);
    assert_eq!((seed0.p, seed0.k), (historical.p, historical.k));
    let seed1 = curve::instance_seeded(12, 1);
    assert_ne!(seed1.k, historical.k);
    assert_eq!(curve::smallest_k(&seed1), Some(seed1.k));
}

#[test]
fn a_seeded_circuit_smoke_is_solved_by_activity() {
    // Not just the historical instance: seed 1 at 6 bits, recovered and
    // checked on the curve like every bench line.
    let instance = curve::circuit_instance_seeded(6, 1);
    let formula = curve::circuit_formula(&instance);
    let attempt = solve(
        formula.vars,
        &formula.clauses,
        AMPLE,
        Options {
            branching: Branching::Activity,
            ..Options::default()
        },
    )
    .unwrap();
    let Witness::Model(model) = &attempt.witness else {
        panic!("6 bits, seed 1: not solved");
    };
    assert!(model_satisfies(&formula.clauses, &[], model));
    let k = formula.read_k(model);
    assert_eq!(k, instance.k);
    assert_eq!(
        curve::mul(instance.p, instance.a, k, Some(instance.base)),
        Some(instance.q),
        "kP != Q"
    );
}
