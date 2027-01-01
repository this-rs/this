//! Synthetic bounded inverse-imaging witness; no clinical data or MR hardware.
use this_inert_generator::resolve::{Limits, Query, Theory, Verdict};
const N: usize = 32;
const M: usize = N * N;
const EPS: f64 = 1e-10;
fn fields() -> [Vec<f64>; 3] {
    let mut a = vec![0.; M];
    let mut b = a.clone();
    let mut c = a.clone();
    for y in 0..N {
        for x in 0..N {
            let xx = x as f64;
            let yy = y as f64;
            let v = 0.34
                + 0.32 * (-((xx - 10.).powi(2) + (yy - 18.).powi(2)) / 45.).exp()
                + 0.25 * (-((xx - 23.).powi(2) + (yy - 9.).powi(2)) / 29.).exp();
            let i = y * N + x;
            a[i] = v;
            b[i] = v + if (x + y) % 2 == 0 { 0.12 } else { -0.12 };
            c[i] = v + 0.04;
        }
    }
    [a, b, c]
}
fn measure(field: &[f64], kx: usize, ky: usize) -> [f64; 2] {
    let mut out = [0., 0.];
    for y in 0..N {
        for x in 0..N {
            let th = -std::f64::consts::TAU * ((kx * x + ky * y) as f64) / (N as f64);
            let (s, c) = th.sin_cos();
            out[0] += field[y * N + x] * c / M as f64;
            out[1] += field[y * N + x] * s / M as f64;
        }
    }
    out
}
fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
fn solve(candidates: &[Vec<f64>; 3], samples: &[(usize, usize)]) -> ([Verdict; 3], [bool; 3]) {
    let mut t = Theory::new();
    let names = ["smooth", "fine_structure", "different_mean"];
    t.choice("underlying_signal", &names).unwrap();
    let literals = names.map(|name| t.pick("underlying_signal", name).unwrap());
    let truth = &candidates[1];
    for (i, candidate) in candidates.iter().enumerate() {
        if samples
            .iter()
            .any(|&(kx, ky)| distance(measure(candidate, kx, ky), measure(truth, kx, ky)) > EPS)
        {
            t.known(!literals[i]).unwrap();
        }
    }
    let ans = t.resolve(
        &Query {
            why: literals.to_vec(),
            repairs: 1,
            consequences: false,
        },
        Limits::DEFAULT,
    );
    (
        std::array::from_fn(|i| ans.reasons()[i].verdict),
        std::array::from_fn(|i| ans.reasons()[i].proof.is_some()),
    )
}
#[test]
fn sparse_fourier_does_not_identify_fine_structure() {
    let c = fields();
    let mut samples = vec![];
    for ky in 0..N {
        for kx in 0..N {
            if kx.min(N - kx) <= 4 && ky.min(N - ky) <= 4 {
                samples.push((kx, ky));
            }
        }
    }
    assert_eq!(samples.len(), 81);
    let (a, ap) = solve(&c, &samples);
    println!("81 frequencies: {a:?}, proofs {ap:?}");
    assert_eq!(a, [Verdict::Open, Verdict::Open, Verdict::RuledOut]);
    assert!(ap[2]);
    samples.push((16, 16));
    let (b, bp) = solve(&c, &samples);
    println!("82 frequencies: {b:?}, proofs {bp:?}");
    assert_eq!(b, [Verdict::RuledOut, Verdict::Follows, Verdict::RuledOut]);
    assert!(bp.into_iter().all(|v| v));
}
