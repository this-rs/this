//! Measured Fourier components for a small offline E/B regression. The five
//! windows are selected using B alone. No component is synthesized from Maxwell.
use super::*;

type Probes = [V3; 4];

// Optional single-plane-wave model. Estimate the spatial phase gradient in
// rad/km from the relative complex phases, not from the measured dB/dt.
// A wave vector inferred from B still shares data with the test target.
fn phase_gradient(r: Probes, [re, im]: [Probes; 2]) -> V3 {
    let (u, v) = (mean(re), mean(im));
    let phases = std::array::from_fn(|i| {
        let x = dot(re[i], u) + dot(im[i], v);
        let y = dot(im[i], u) - dot(re[i], v);
        assert!(x > 0., "ambiguous phase branch");
        [y.atan2(x), 0., 0.]
    });
    gradient(r, phases).map(|row| row[0])
}

#[test]
fn compare_five_magnetic_peaks_with_measured_electric_fields() {
    let mesh = Mesh::new(4, 0.125).unwrap();
    let rows: Vec<_> = include_str!("peaks.csv")
        .lines()
        .skip(1)
        .map(|row| row.split(',').collect::<Vec<_>>())
        .collect();
    assert_eq!(rows.len(), 20);
    let mut total = 0.;
    let mut residual = [0.; 3];
    let mut reversed = [0.; 3];
    let (mut div, mut grad) = (0., 0.);
    let cases = [
        ("05:03:12", "1.0", "239", 0.65139369),
        ("04:35:06", "1.0", "218", 0.66894275),
        ("04:38:56", "1.5", "256", 1.76212406),
        ("06:11:58", "2.0", "204", 2.47039417),
        ("08:06:22", "1.0", "196", 1.04662966),
    ];
    for (group, (time, hz, count, reference)) in rows.as_chunks::<4>().0.iter().zip(cases) {
        for (i, row) in group.iter().enumerate() {
            assert_eq!(row.len(), 25);
            assert_eq!(row[..3], [time, hz, count]);
            assert_eq!(row[3].parse::<usize>().unwrap(), i + 1);
        }
        let vector = |start: usize| -> Probes {
            std::array::from_fn(|i| std::array::from_fn(|a| group[i][start + a].parse().unwrap()))
        };
        let r = vector(4);
        let e = [vector(7), vector(10)];
        let b = [vector(13), vector(16)];
        let observed = [mean(vector(19)), mean(vector(22))];
        let k_e = phase_gradient(r, e);
        let k_b = phase_gradient(r, b);
        let mut error = [0.; 3];
        let energy: f64 = observed.map(norm2).iter().sum();
        total += energy;
        for part in 0..2 {
            // Derivative of exp(i k.r) gives i k. Keep real and imaginary
            // quadratures separate when evaluating the real-valued stencil.
            let plane = |k: V3| {
                let v = mean(e[1 - part]);
                let sign = if part == 0 { -1. } else { 1. };
                k.map(|d| v.map(|c| sign * d * c))
            };
            let gb = gradient(r, b[part]);
            grad += gb.map(norm2).iter().sum::<f64>();
            let models = [gradient(r, e[part]), plane(k_e), plane(k_b)];
            for (i, ge) in models.into_iter().enumerate() {
                let (pred, _, div_b, _) = local_yee(&mesh, ge, gb);
                if i == 0 {
                    div += div_b * div_b;
                }
                error[i] += norm2(sub(observed[part], pred));
                reversed[i] += norm2(sub(observed[part], pred.map(|x| -x)));
            }
        }
        let relative = error.map(|sq| (sq / energy).sqrt());
        println!("{time} UTC at {hz} Hz, relative errors {relative:?}");
        assert!((relative[0] - reference).abs() < 1e-6);
        for i in 0..3 {
            residual[i] += error[i];
        }
    }
    // Regression targets from independent Python gradients, not acceptance thresholds.
    assert!(((div / grad).sqrt() - 0.09283628).abs() < 1e-6);
    let ratios = residual.map(|sq| (sq / total).sqrt());
    let opposite = reversed.map(|sq| (sq / total).sqrt());
    println!("Direct, k(E), k(B): {ratios:?}, reversed sign {opposite:?}");
    for (i, reference) in [1.37344609, 0.93497084, 0.49870955].into_iter().enumerate() {
        assert!((ratios[i] - reference).abs() < 1e-6);
        assert!(ratios[i] < opposite[i]);
    }
}
