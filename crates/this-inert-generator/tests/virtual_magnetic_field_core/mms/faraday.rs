//! Estimate a spectral spatial derivative from E. Keep the unadjusted Yee
//! result as a separate observable. A fitted derivative is not a Maxwell test.
use super::*;
use refine::{CHECK, DEPTH};
use this_inert_generator::descent::Limits;

const TRAIN: [&str; 7] = [
    "07:19:04", "07:26:04", "07:27:14", "07:37:44", "07:48:14", "07:56:04", "07:58:44",
];
const TRANSFER: [&str; 7] = [
    "05:06:54", "05:11:34", "05:15:54", "05:21:04", "05:28:04", "05:30:54", "05:41:24",
];

struct Estimate {
    raw: V3,
    basis: [V3; 3],
}

impl Estimate {
    fn predict(&self, coeff: V3) -> V3 {
        std::array::from_fn(|d| dot(coeff, self.basis.map(|v| v[d])))
    }
}

// Input in km, mV/m and Hz. Only the frequency selection for the peak
// experiment depends on B. The fixed-frequency control removes this dependency.
fn electric(mesh: &Mesh, r: [V3; 4], e: [Harmonic; 4], hz: f64) -> [Estimate; 2] {
    let m = [0, 1].map(|p| mean(e.map(|v| v[p])));
    let g = [0, 1].map(|p| gradient(r, e.map(|v| v[p])));
    let power = e.iter().flatten().copied().map(norm2).sum::<f64>() / 4.;
    assert!(power > 0. && power.is_finite());
    let coherence = (norm2(m[0]) + norm2(m[1])) / power;
    // Phase slope weighted by coherence. This form avoids division by |m|².
    let k = std::array::from_fn(|d| (dot(g[1][d], m[0]) - dot(g[0][d], m[1])) / power);
    let scale_z = |[x, y, z]: V3| [x, y, z * 0.5];
    [0, 1].map(|p| {
        let curl = |ge| local_yee(mesh, ge, [[0.; 3]; 3]).0;
        // Real and imaginary parts of -i k × mean(E), in nT/s.
        let wave =
            |q| cross(q, scale_z(m[1 - p])).map(|v| if p == 0 { 1000. * v } else { -1000. * v });
        // Starting grid spacings in physical coefficients: 0.01/km, 0.2, 0.2.
        let basis = [
            wave([0.01, 0., 0.]),
            wave(k).map(|v| v * 0.2),
            curl(g[p].map(scale_z)).map(|v| v * 0.2 * coherence),
        ]
        .map(|v| v.map(|x| x * hz.sqrt()));
        Estimate {
            raw: curl(g[p]),
            basis,
        }
    })
}

struct Sample {
    episode: usize,
    weight: f64,
    estimate: Estimate,
    observed: V3,
}

fn samples(rows: &[Spectrum<'_>], label: &str) -> Vec<Sample> {
    let mesh = Mesh::new(4, 0.125).unwrap();
    let mut windows = std::collections::BTreeMap::new();
    let mut out = vec![];
    let starts = if label == "independent" {
        TRAIN
    } else {
        TRANSFER
    };
    for row in rows.iter().filter(|row| row.label == label) {
        let (valid, bits) = windows.entry(row.utc).or_insert((row.valid, 0u8));
        assert_eq!(*valid, row.valid);
        assert_eq!(*bits & row.bits, 0);
        *bits |= row.bits;
        if label == "fixed" {
            assert_eq!(row.hz, 2.);
        }
        let episode = starts
            .partition_point(|&start| start <= row.utc)
            .checked_sub(1)
            .unwrap();
        let estimates = electric(
            &mesh,
            row.sites.map(|s| s.r),
            row.sites.map(|s| s.e),
            row.hz,
        );
        for (p, estimate) in estimates.into_iter().enumerate() {
            out.push(Sample {
                episode,
                weight: f64::from(row.bits.count_ones()),
                estimate,
                observed: mean(row.sites.map(|s| s.rate[p])),
            });
        }
    }
    assert!(
        windows
            .values()
            .all(|&(valid, bits)| bits == 15 && (3..=256).contains(&valid))
    );
    let count = windows.values().map(|(valid, _)| valid).sum::<usize>();
    let expected = match label {
        "independent" => (246, 55_940, 331),
        "transfer" => (251, 57_329, 367),
        "fixed" => (251, 57_329, 251),
        _ => unreachable!(),
    };
    assert_eq!((windows.len(), count, out.len() / 2), expected);
    out
}

struct Fit {
    gain: f64,
    path: Vec<V3>,
}

fn fit(train: &[&Sample]) -> Fit {
    let num = train
        .iter()
        .map(|s| s.weight * dot(s.observed, s.estimate.raw))
        .sum::<f64>();
    let den = train
        .iter()
        .map(|s| s.weight * norm2(s.estimate.raw))
        .sum::<f64>();
    let loss = |v: V3| {
        if v.iter().any(|&a| a < 0.) {
            return f64::MAX;
        }
        train
            .iter()
            .map(|s| s.weight * norm2(sub(s.observed, s.estimate.predict(v))))
            .sum()
    };
    let path = refine::search([0.; 3], 1., loss, Limits::default()).unwrap();
    assert!(path[DEPTH].iter().all(|&a| a > 0.));
    Fit {
        gain: num / den,
        path,
    }
}

#[derive(Default)]
struct Errors {
    energy: f64,
    sums: [f64; 9],
}

impl Errors {
    fn add(&mut self, s: &Sample, fit: &Fit) {
        let raw = s.estimate.raw;
        let predictions = CHECK.map(|level| s.estimate.predict(fit.path[level]));
        let baselines = [
            raw,
            raw.map(|x| -x),
            raw.map(|x| x * fit.gain),
            predictions[CHECK.len() - 1].map(|x| -x),
        ];
        self.energy += s.weight * norm2(s.observed);
        for (sum, prediction) in self
            .sums
            .iter_mut()
            .zip(baselines.into_iter().chain(predictions.into_iter().skip(1)))
        {
            *sum += s.weight * norm2(sub(s.observed, prediction));
        }
    }

    fn check(&self, name: &str, reference: [f64; 9]) {
        let ratios = self.sums.map(|v| (v / self.energy).sqrt());
        println!(
            "Faraday {name} raw / reversed raw / gain / reversed fit / levels 1,2,4,8,16 {ratios:?}"
        );
        for (actual, expected) in ratios.into_iter().zip(reference) {
            assert!((actual - expected).abs() < 1e-7);
        }
    }
}

#[test]
fn faraday_gradient_by_held_out_burst() {
    let original = samples(&spectra(include_str!("spatial.csv")), "independent");
    let mut errors = Errors::default();
    for held in 0..TRAIN.len() {
        let train: Vec<_> = original.iter().filter(|s| s.episode != held).collect();
        let model = fit(&train);
        let mut count = 0;
        for s in original.iter().filter(|s| s.episode == held) {
            errors.add(s, &model);
            count += 1;
        }
        assert!(count > 0);
    }
    // Independent complex NumPy computation using a spatial pseudoinverse.
    errors.check(
        "cross-validation",
        [
            2.6549782537,
            3.4229141086,
            0.9280184287,
            1.5175105013,
            0.7951977564,
            0.7603500200,
            0.7554670633,
            0.7535548910,
            0.7535706750,
        ],
    );

    let model = fit(&original.iter().collect::<Vec<_>>());
    // Compare the dyadic solution to unconstrained least squares in physical units.
    let [a, b, c] = model.path[DEPTH];
    let coeff = [0.01 * a, 0.2 * b, 0.2 * c];
    println!("Faraday frozen fit {coeff:?}, scalar gain {}", model.gain);
    assert!(norm2(sub(coeff, [0.01142207289, 0.16769514590, 0.11616858496])).sqrt() < 2e-6);
    let other = spectra(include_str!("holdout.csv"));
    assert_eq!(other.len(), 367 + 251);
    for (label, reference) in [
        (
            "transfer",
            [
                2.0601509361,
                3.0007274232,
                0.8818584301,
                1.4950003579,
                0.7327475598,
                0.7321138696,
                0.7289144071,
                0.7312891476,
                0.7313226488,
            ],
        ),
        (
            "fixed",
            [
                3.2817794992,
                3.8863486205,
                0.9641969598,
                1.4047506541,
                0.9558759936,
                0.9059652916,
                0.9131687154,
                0.9095235779,
                0.9095560200,
            ],
        ),
    ] {
        let mut check = Errors::default();
        for s in samples(&other, label) {
            check.add(&s, &model);
        }
        check.check(label, reference);
    }
}

// Full spectrum, no peak selection. Each 5 x 5 matrix is the real Gram
// matrix of [observed, raw, basis_0, basis_1, basis_2] for an entire band.
// Evaluating a quadratic form is equivalent to replaying every complex sample.
#[derive(Default)]
struct Band {
    gram: [[f64; 5]; 5],
    pairs: usize,
}

impl Band {
    fn loss(&self, v: [f64; 5]) -> f64 {
        let mut total = 0.;
        for (a, row) in v.iter().zip(self.gram) {
            for (b, x) in v.iter().zip(row) {
                total += a * b * x;
            }
        }
        total
    }

    fn fit(&self) -> V3 {
        let loss = |[a, b, c]: V3| {
            if a < 0. || b < 0. || c < 0. {
                return f64::MAX;
            }
            self.loss([-1., 0., a, b, c])
        };
        refine::search([0.; 3], 1., loss, Limits::default()).unwrap()[DEPTH]
    }
}

#[test]
fn faraday_all_frequencies_without_magnetic_selection() {
    let mut groups: [[Band; 5]; 3] = Default::default();
    let mut valid = std::collections::BTreeMap::new();
    let mut seen = BTreeSet::new();
    for line in include_str!("bands.csv").lines().skip(1) {
        let mut row = line.split(',');
        let group = match row.next().unwrap() {
            "train" => 0,
            "transfer" => 1,
            "control" => 2,
            _ => panic!("unknown group"),
        };
        let tag = row.next().unwrap();
        let count = row.next().unwrap().parse::<usize>().unwrap();
        assert_eq!(*valid.entry(tag).or_insert((group, count)), (group, count));
        let low = row.next().unwrap().parse::<usize>().unwrap();
        assert!(low.is_power_of_two() && low <= 16 && seen.insert((tag, low)));
        let band = &mut groups[group][low.ilog2() as usize];
        band.pairs += row.next().unwrap().parse::<usize>().unwrap();
        for i in 0..5 {
            for j in i..5 {
                let x = row.next().unwrap().parse::<f64>().unwrap();
                band.gram[i][j] += x;
                if j != i {
                    band.gram[j][i] += x;
                }
            }
        }
        assert!(row.next().is_none());
    }
    assert_eq!(seen.len(), 85);
    assert_eq!(valid.len(), 17);
    let mut support = [0; 3];
    for &(group, count) in valid.values() {
        support[group] += count;
    }
    assert_eq!(support, [55_940, 57_329, 20_413]);

    // Reuse the peak-trained predictor as a control on all frequencies.
    let peaks = samples(&spectra(include_str!("spatial.csv")), "independent");
    let [x, y, z] = fit(&peaks.iter().collect::<Vec<_>>()).path[DEPTH];
    let trained = groups[0].each_ref().map(Band::fit);
    let reference = [
        [
            5.4088891198,
            0.9704645774,
            1.1685834350,
            0.9042040096,
            1.2438818833,
        ],
        [
            4.0109430103,
            0.9598617433,
            1.0325457343,
            0.8922259081,
            1.2117454038,
        ],
        [
            4.7033497336,
            0.9493379282,
            1.1112451586,
            0.8874321081,
            1.2744750668,
        ],
    ];
    for (group, bands) in groups.iter().enumerate() {
        let mut energy = 0.;
        let mut errors = [0.; 5];
        for (j, band) in bands.iter().enumerate() {
            assert_eq!(band.pairs, [246, 251, 90][group] * [2, 4, 8, 16, 29][j]);
            let [a, b, c] = trained[j];
            let g = groups[0][j].gram;
            let gain = g[0][1] / g[1][1];
            let choices = [
                [-1., 1., 0., 0., 0.],
                [-1., gain, 0., 0., 0.],
                [-1., 0., x, y, z],
                [-1., 0., a, b, c],
                [1., 0., a, b, c],
            ];
            if group == 2 {
                let score = (band.loss(choices[3]) / band.gram[0][0]).sqrt();
                let expected = [
                    0.8543467361,
                    0.8640893314,
                    0.8529175481,
                    0.9581798108,
                    0.9979626813,
                ];
                assert!((score - expected[j]).abs() < 1e-7);
            }
            energy += band.gram[0][0];
            for (sum, v) in errors.iter_mut().zip(choices) {
                *sum += band.loss(v);
            }
        }
        let ratios = errors.map(|s: f64| (s / energy).sqrt());
        println!("Faraday 1-30 Hz group {group} raw / gain / peaks / bands / reversed {ratios:?}");
        for (actual, expected) in ratios.into_iter().zip(reference[group]) {
            assert!((actual - expected).abs() < 1e-7);
        }
    }
}
