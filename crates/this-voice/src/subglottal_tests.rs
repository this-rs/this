use crate::{RATE, subglottal::Trachea};
use std::f64::consts::TAU;

#[test]
fn pressure_echo_is_causal_at_the_fractional_round_trip() {
    // Cancel local losses by subtracting an otherwise identical longer line.
    for length in [0.09, 0.148, 0.198] {
        let delay = 2. * length * f64::from(RATE) / 346.;
        let mut a = Trachea::new(length);
        let mut b = Trachea::new(0.22);
        let mut echo = Vec::new();
        for n in 0..=delay.floor() as usize + 1 {
            let input = if n == 0 { 1e-4 } else { 0. };
            let left = a.step(600., 0.0001, input);
            let right = b.step(600., 0.0001, input);
            assert_eq!(left.1, input);
            echo.push(left.0 - right.0);
        }
        let k = delay.floor() as usize;
        assert!(echo[..k].iter().all(|&x| x == 0.));
        assert!(echo[k] > 0. && echo[k + 1] > 0.);
        // The slow mean-flow subtraction slightly reduces the second tap.
        let at = k as f64 + echo[k + 1] / (echo[k] + echo[k + 1]);
        assert!((at - delay).abs() < 0.003);
    }
}

#[test]
fn resonance_moves_with_the_tube_length_and_decays_after_supply_stops() {
    let response = |length: f64, f: f64| {
        let mut line = Trachea::new(length);
        let mut energy = 0.;
        let n = RATE as usize / 4;
        for i in 0..n {
            let flow = 1e-4 + 7e-5 * (TAU * f * i as f64 / f64::from(RATE)).sin();
            let (p, q) = line.step(650., 1e-4, flow);
            assert_eq!(q, flow);
            if i >= n / 2 {
                energy += (p - 650.).powi(2);
            }
        }
        for i in 0..n {
            let (p, q) = line.step(650., 0., 0.);
            assert_eq!(q, 0.);
            if i == n - 1 {
                assert!((p - 650.).abs() < 1e-5);
            }
        }
        energy
    };
    for length in [0.10, 0.148, 0.20] {
        let first = 346. / (4. * length);
        let peak = response(length, first);
        for f in [first * 0.70, first * 1.30, first * 2.] {
            assert!(peak > 1.8 * response(length, f));
        }
    }
}

#[test]
fn bernoulli_solution_handles_near_zero_pressure_and_conserves_dc() {
    let mut line = Trachea::new(0.148);
    let area = 1.2e-5;
    for input in [0., 1e-14, 0.002, 190., 750., 1200., 340., 0.] {
        // With the valve held open the small-signal slope of sqrt(dp)
        // is singular at zero. Convergence of the flow mean is then
        // much slower than in phonation. Test decay rather than assuming
        // a silent span still has this artificial constant aperture.
        let steps = if input < 1. { RATE * 10 } else { RATE / 2 };
        let mut early = 0.;
        for j in 0..steps {
            let (p, q) = line.step(input, area, 0.002);
            assert!(p.is_finite() && p >= 0. && q >= 0.);
            assert!((q - area * (2. * p / 1.2).sqrt()).abs() < 1e-10);
            if j == RATE / 2 - 1 {
                early = (p - input).abs();
            }
            if j == steps - 1 {
                if input == 0. && early > 0. {
                    assert!(early < 0.01 && p < early * 0.01);
                } else {
                    assert!((p - input).abs() < 1e-6, "{input}: {p}");
                }
            }
        }
    }
}
