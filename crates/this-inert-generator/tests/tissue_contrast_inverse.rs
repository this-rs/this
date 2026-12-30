//! Virtual normalized imaging phantom; no patient, device or clinical sequence.
use this_inert_generator::resolve::{Limits, Query, Theory, Verdict};
const N: usize = 8;
const EPS: f64 = 0.001;
// Two declared virtual materials deliberately share the first contrast.
fn amplitude(material: usize, observation: usize) -> f64 {
    let t2 = if material == 0 { 0.4f64 } else { 0.8f64 };
    let t = [0.2, 0.6][observation];
    let rho = 0.35 * (0.2 / t2).exp();
    rho * (-t / t2).exp()
}
fn signal(config: [usize; 2], contrast: usize, kx: usize) -> [f64; 2] {
    let mut s = [0., 0.];
    for z in 0..N {
        for y in 0..N {
            for x in 0..N {
                let q =
                    (x as f64 - 3.5).powi(2) + (y as f64 - 3.5).powi(2) + (z as f64 - 3.5).powi(2);
                if q > 13. {
                    continue;
                }
                let a = amplitude(config[usize::from(x >= 4)], contrast) / (N * N * N) as f64;
                let p = -std::f64::consts::TAU * (x * kx) as f64 / N as f64;
                let (si, co) = p.sin_cos();
                s[0] += a * co;
                s[1] += a * si;
            }
        }
    }
    s
}
fn dist(x: [f64; 2], y: [f64; 2]) -> f64 {
    (x[0] - y[0]).hypot(x[1] - y[1])
}
#[test]
fn equal_shape_different_virtual_tissues_need_contrast_and_spatial_information() {
    let configs = [[0, 0], [0, 1], [1, 0], [1, 1]];
    let truth = configs[1];
    let samples = [(0, 0), (1, 0), (1, 1)];
    assert!((amplitude(0, 0) - amplitude(1, 0)).abs() < 1e-14);
    for noise in [0., 0.0002] {
        for stage in 1..=3 {
            let mut t = Theory::new();
            let names = ["aa", "ab", "ba", "bb"];
            t.choice("two_regions", &names).unwrap();
            let lit = names.map(|name| t.pick("two_regions", name).unwrap());
            let observed = samples[..stage]
                .iter()
                .map(|&(ch, k)| {
                    let s = signal(truth, ch, k);
                    [s[0] + noise, s[1] - noise]
                })
                .collect::<Vec<_>>();
            let valid = configs.map(|r| {
                samples[..stage]
                    .iter()
                    .zip(&observed)
                    .all(|(&(ch, k), &s)| dist(signal(r, ch, k), s) <= EPS)
            });
            let count = valid.iter().filter(|&&b| b).count();
            assert_eq!(count, [4, 2, 1][stage - 1]);
            for (i, &ok) in valid.iter().enumerate() {
                if !ok {
                    t.known(!lit[i]).unwrap();
                }
            }
            let ans = t.resolve(
                &Query {
                    why: lit.to_vec(),
                    repairs: 1,
                    consequences: false,
                },
                Limits::DEFAULT,
            );
            for (i, r) in ans.reasons().iter().enumerate() {
                let want = if !valid[i] {
                    Verdict::RuledOut
                } else if count == 1 {
                    Verdict::Follows
                } else {
                    Verdict::Open
                };
                assert_eq!(r.verdict, want);
                if want != Verdict::Open {
                    assert!(r.proof.is_some());
                }
            }
            println!(
                "noise {noise} observations {stage}: {count} layouts, truth {:?}",
                ans.reasons()[1].verdict
            );
        }
    }
}
