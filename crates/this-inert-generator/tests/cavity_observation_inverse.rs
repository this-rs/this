//! Synthetic virtual object with internal void, normalized Fourier observation.
use this_inert_generator::resolve::{Limits, Query, Theory, Verdict};
const N: usize = 8;
const EPS: f64 = 0.002;
fn signal(loc: [usize; 3], k: [usize; 3]) -> [f64; 2] {
    let mut s = [0., 0.];
    for z in 0..N {
        for y in 0..N {
            for x in 0..N {
                let p = [x, y, z];
                let inside = (0..3).all(|j| loc[j] <= p[j] && p[j] < loc[j] + 2);
                let v = if inside { 0. } else { 0.8 } / (N * N * N) as f64;
                let phase = -std::f64::consts::TAU
                    * ((0..3).map(|j| p[j] * k[j]).sum::<usize>() as f64)
                    / N as f64;
                let (sn, cs) = phase.sin_cos();
                s[0] += v * cs;
                s[1] += v * sn;
            }
        }
    }
    s
}
fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
#[test]
fn location_is_identified_only_after_sufficient_observations() {
    let mut locations = vec![];
    for z in [1, 3, 5] {
        for y in [1, 3, 5] {
            for x in [1, 3, 5] {
                locations.push([x, y, z]);
            }
        }
    }
    let truth = [3, 1, 5];
    let samples = [[0, 0, 0], [1, 1, 1], [2, 1, 0], [1, 0, 0]];
    let names = locations
        .iter()
        .map(|p| format!("c{}-{}-{}", p[0], p[1], p[2]))
        .collect::<Vec<_>>();
    for noise in [0., 0.0005] {
        for stage in 1..=4 {
            let mut t = Theory::new();
            t.choice("cavity", &names).unwrap();
            let lit = names
                .iter()
                .map(|s| t.pick("cavity", s).unwrap())
                .collect::<Vec<_>>();
            let obs = samples[..stage]
                .iter()
                .map(|k| {
                    let v = signal(truth, *k);
                    [v[0] + noise, v[1] - noise]
                })
                .collect::<Vec<_>>();
            let valid = locations
                .iter()
                .map(|&p| {
                    samples[..stage]
                        .iter()
                        .zip(&obs)
                        .all(|(&k, &v)| dist(signal(p, k), v) <= EPS)
                })
                .collect::<Vec<_>>();
            for (i, &ok) in valid.iter().enumerate() {
                if !ok {
                    t.known(!lit[i]).unwrap();
                }
            }
            let ans = t.resolve(
                &Query {
                    why: lit.clone(),
                    repairs: 1,
                    consequences: false,
                },
                Limits::DEFAULT,
            );
            let count = valid.iter().filter(|&&q| q).count();
            let tix = locations.iter().position(|&x| x == truth).unwrap();
            assert!(valid[tix]);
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
                "noise {noise} measurements {stage}: {count} candidates, truth {:?}",
                ans.reasons()[tix].verdict
            );
            if noise == 0. {
                assert_eq!(count, [27, 7, 2, 1][stage - 1]);
            }
            if stage == 4 {
                assert_eq!(count, 1);
            }
        }
    }
}
