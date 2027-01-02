use Axis::{X, Y, Z};
use this_physics::quantum::{Axis, Spin};

const INITIAL: Spin = Spin {
    bloch: [0.0, 0.96, -0.28],
    angle: 2.0,
    axis: X,
};

// Independent solution in Hilbert space: exp(-i H Δt/ℏ) on (3/5, 4i/5).
// Evaluate the three Pauli expectations from the two complex amplitudes.
fn oracle(angle: f64) -> [f64; 3] {
    let (s, c) = (angle / 2.0).sin_cos();
    let (ar, ai) = (0.6 * c, -0.6 * s);
    let (br, bi) = (-0.8 * s, 0.8 * c);
    [
        2.0 * (ar * br + ai * bi),
        2.0 * (ar * bi - ai * br),
        ar * ar + ai * ai - br * br - bi * bi,
    ]
}

fn purity(state: Spin) -> f64 {
    (1.0 + state.bloch.iter().map(|x| x * x).sum::<f64>()) / 2.0
}

#[test]
fn analytic_envelope_order_and_wrong_precession() {
    for angle in [-8.0, -2.0, 0.0, 1e-8, 2.0, 8.0] {
        let spin = Spin { angle, ..INITIAL };
        let expected = oracle(angle);
        for n in [1, 8, 64, 128, 4096] {
            let actual = spin.evolve(n).unwrap();
            for (axis, exact) in [X, Y, Z].into_iter().zip(expected) {
                let error = (Spin { axis, ..actual }.mean() - exact).abs();
                assert!(error <= spin.error_bound(n));
            }
        }
    }
    let exact = oracle(INITIAL.angle)[0];
    let error = |n| (INITIAL.evolve(n).unwrap().mean() - exact).abs();
    assert!((3.98..4.02).contains(&(error(64) / error(128))));
    // Reversing the Hamiltonian preserves purity and energy too. The phase
    // witness must nevertheless reject it.
    let reversed = Spin {
        angle: -INITIAL.angle,
        ..INITIAL
    }
    .evolve(128)
    .unwrap();
    assert!((reversed.mean() - exact).abs() > INITIAL.error_bound(128));
}

#[test]
fn pure_and_mixed_invariants_reversal_and_uncertainty() {
    let var_y = Spin { axis: Y, ..INITIAL }.variance();
    assert!((INITIAL.variance() * var_y - INITIAL.bloch[2].powi(2)).abs() < 1e-15);
    for bloch in [INITIAL.bloch, [1.0, 0.0, 0.0], [0.1, -0.4, 0.7], [0.0; 3]] {
        let state = Spin { bloch, ..INITIAL };
        let next = state.evolve(4096).unwrap();
        assert_eq!(next.bloch[2], bloch[2]);
        assert!((purity(state) - purity(next)).abs() < 1e-11);
        let var_y = Spin { axis: Y, ..next }.variance();
        assert!(next.variance() * var_y + 1e-14 >= bloch[2].powi(2));
        let back = Spin {
            angle: -state.angle,
            ..next
        }
        .evolve(4096)
        .unwrap();
        for (a, b) in back.bloch.into_iter().zip(bloch) {
            assert!((a - b).abs() < 1e-11);
        }
    }
}

#[test]
fn read_and_unread_projections_are_distinct() {
    let state = Spin { axis: Z, ..INITIAL };
    let p = state.probability_plus();
    assert_eq!(p, 0.36);
    let up = state.condition(true).unwrap();
    let down = state.condition(false).unwrap();
    assert_eq!((up.mean(), down.mean()), (1.0, -1.0));
    assert_eq!(up.variance(), 0.0);
    assert_eq!(up.condition(false), None);
    assert_eq!(down.condition(true), None);
    let unread = state.dephase().unwrap();
    assert_eq!(unread.mean(), state.mean());
    assert_eq!(unread.mean(), p * up.mean() + (1.0 - p) * down.mean());
    assert_eq!(unread.evolve(1), Some(unread));
    assert_eq!(Spin { axis: Y, ..unread }.mean(), 0.0);
    assert_eq!(Spin { axis: Y, ..state }.mean(), 0.96);
}

#[test]
fn invalid_density_or_work_cannot_reach_a_prediction() {
    for spin in [
        Spin {
            bloch: [0.8, 0.8, 0.0],
            ..INITIAL
        },
        Spin {
            bloch: [0.0, f64::NAN, 0.0],
            ..INITIAL
        },
        Spin {
            angle: f64::INFINITY,
            ..INITIAL
        },
        Spin {
            angle: -8.001,
            ..INITIAL
        },
    ] {
        assert!(!spin.valid());
        assert!(spin.probability_plus().is_nan());
        assert_eq!(spin.evolve(1), None);
        assert_eq!(spin.condition(true), None);
        assert_eq!(spin.dephase(), None);
    }
    for n in [0, 4097, u32::MAX] {
        assert_eq!(INITIAL.evolve(n), None);
        assert!(!INITIAL.error_bound(n).is_finite());
    }
}
