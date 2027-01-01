//! Hold out one MMS probe at a time. Predict a spectral dB/dt from three sites.
//! This is an interpolation experiment. The direct Faraday tests remain separate.
use super::*;

#[path = "gradient.rs"]
mod gradients;

#[path = "faraday.rs"]
mod faraday;

#[path = "refine.rs"]
mod refine;

type Harmonic = [V3; 2]; // real and imaginary parts

#[derive(Clone, Copy)]
struct Site {
    r: V3,          // km
    e: Harmonic,    // mV/m
    b: Harmonic,    // nT
    rate: Harmonic, // nT/s
}

fn unit(v: V3) -> Option<V3> {
    let n = norm2(v).sqrt();
    (n.is_finite() && n > 0.).then(|| v.map(|a| a / n))
}

// Normal equations for the real wave vector k (rad/km) minimizing
// sum |dB/dt + i 1000 k x E|^2 at the three training sites.
fn wave_number(train: &[Site; 3]) -> Option<V3> {
    let mut gram = [[0.; 3]; 3];
    let mut rhs = [0.; 3];
    for s in train {
        let [re, im] = s.e;
        let [dr, di] = s.rate;
        let v = sub(cross(im, dr), cross(re, di));
        for a in 0..3 {
            rhs[a] += v[a] * 1e-3;
            gram[a][a] += norm2(re) + norm2(im);
            for j in 0..3 {
                gram[a][j] -= re[a] * re[j] + im[a] * im[j];
            }
        }
    }
    let [u, v, w] = gram;
    let det = dot(u, cross(v, w));
    let scale = u[0] + v[1] + w[2];
    if !det.is_finite() || det <= 1e-12 * scale.powi(3) {
        return None;
    }
    let k = [cross(v, w), cross(w, u), cross(u, v)].map(|row| dot(row, rhs) / det);
    finite3(k).then_some(k)
}

// A stronger control than a plain average: estimate phase in the triangle
// from B alone. Choose the perpendicular component by minimizing sum |k.B|^2.
fn magnetic_wave_number(train: &[Site; 3]) -> Option<V3> {
    let mean: Harmonic = std::array::from_fn(|p| {
        std::array::from_fn(|a| train.iter().map(|s| s.b[p][a]).sum::<f64>() / 3.)
    });
    let phase = train.map(|s| {
        let [re, im] = s.b;
        (dot(im, mean[0]) - dot(re, mean[1])).atan2(dot(re, mean[0]) + dot(im, mean[1]))
    });
    let x = sub(train[1].r, train[0].r);
    let y = sub(train[2].r, train[0].r);
    let area = cross(x, y);
    let normal = unit(area)?;
    let u = cross(y, normal);
    let v = cross(normal, x);
    let tangent = std::array::from_fn(|d| {
        ((phase[1] - phase[0]) * u[d] + (phase[2] - phase[0]) * v[d]) / dot(area, normal)
    });
    let (mut projection, mut weight) = (0., 0.);
    for s in train {
        for b in s.b {
            let z = dot(b, normal);
            projection += z * dot(b, tangent);
            weight += z * z;
        }
    }
    if weight <= 0. {
        return None;
    }
    let k = std::array::from_fn(|a| tangent[a] - normal[a] * projection / weight);
    finite3(k).then_some(k)
}

fn transport(train: &[Site; 3], target_position: V3, k: V3) -> Harmonic {
    let mut out = [[0.; 3]; 2];
    for s in train {
        let (sin, cos) = dot(sub(target_position, s.r), k).sin_cos();
        for a in 0..3 {
            let (x, y) = (s.rate[0][a], s.rate[1][a]);
            out[0][a] += (cos * x - sin * y) / 3.;
            out[1][a] += (sin * x + cos * y) / 3.;
        }
    }
    out
}

#[test]
fn rejects_missing_wave_direction() {
    let s = Site {
        r: [0.; 3],
        e: [[1., 0., 0.], [0.; 3]],
        b: [[0.; 3]; 2],
        rate: [[0.; 3]; 2],
    };
    assert_eq!(wave_number(&[s; 3]), None);
    assert_eq!(magnetic_wave_number(&[s; 3]), None);
    // Construct two independent polarizations with the SI conversion and sign.
    let a = Site {
        rate: [[0.; 3], [0., -20., 10.]],
        ..s
    };
    let b = Site {
        e: [[0.; 3], [0., 1., 0.]],
        rate: [[-20., 0., 30.], [0.; 3]],
        ..s
    };
    let k = wave_number(&[a, b, a]).unwrap();
    assert!(norm2(sub(k, [0.03, 0.01, 0.02])) < 1e-26);
}

#[derive(Default)]
struct Scores {
    energy: f64,
    errors: [f64; 4],
    n: usize,
}

impl Scores {
    fn add(&mut self, train: &[Site; 3], target: Site) {
        let k = wave_number(train).unwrap();
        let magnetic = magnetic_wave_number(train).unwrap();
        // The predictors see only the three training sites and the fourth position.
        let predictions =
            [[0.; 3], magnetic, k, k.map(|x| -x)].map(|q| transport(train, target.r, q));
        self.n += 1;
        for (part, observed) in target.rate.into_iter().enumerate() {
            self.energy += norm2(observed);
            for (sum, pred) in self.errors.iter_mut().zip(predictions) {
                *sum += norm2(sub(pred[part], observed));
            }
        }
    }
}

// Matched direct comparison, using all four sites without fitting a wave.
// This is a centroid residual. It is not the error of the held-out predictor.
#[derive(Default)]
struct Direct {
    rate: f64,
    residual: f64,
    reversed: f64,
    div_b: f64,
    grad_b: f64,
}

impl Direct {
    fn add(&mut self, mesh: &Mesh, sites: [Site; 4], weight: f64) {
        let r = sites.map(|s| s.r);
        for p in 0..2 {
            let ge = gradient(r, sites.map(|s| s.e[p]));
            let gb = gradient(r, sites.map(|s| s.b[p]));
            let observed = mean(sites.map(|s| s.rate[p]));
            let (prediction, _, div, _) = local_yee(mesh, ge, gb);
            self.rate += weight * norm2(observed);
            self.residual += weight * norm2(sub(observed, prediction));
            self.reversed += weight * norm2(sub(observed, prediction.map(|v| -v)));
            self.div_b += weight * div * div;
            self.grad_b += weight * gb.map(norm2).iter().sum::<f64>();
        }
    }

    fn ratios(&self) -> [f64; 3] {
        [
            (self.residual / self.rate).sqrt(),
            (self.reversed / self.rate).sqrt(),
            (self.div_b / self.grad_b).sqrt(),
        ]
    }
}

struct Spectrum<'a> {
    label: &'a str,
    utc: &'a str,
    hz: f64,
    valid: usize,
    bits: u8,
    sites: [Site; 4],
}

fn spectra(csv: &str) -> Vec<Spectrum<'_>> {
    let rows: Vec<_> = csv
        .lines()
        .skip(1)
        .map(|r| r.split(',').collect::<Vec<_>>())
        .collect();
    let (groups, remainder) = rows.as_chunks::<4>();
    assert!(remainder.is_empty());
    groups
        .iter()
        .map(|group| {
            let bits: u8 = group[0][1].parse().unwrap();
            assert!((1..=15).contains(&bits));
            let sites: [Site; 4] = std::array::from_fn(|i| {
                let row = &group[i];
                assert_eq!(row.len(), 27);
                assert_eq!(&row[..5], &group[0][..5]);
                assert_eq!(row[5].parse::<usize>().unwrap(), i + 1);
                let vector = |col: usize| std::array::from_fn(|a| row[col + a].parse().unwrap());
                Site {
                    r: vector(6),
                    e: [vector(9), vector(12)],
                    b: [vector(15), vector(18)],
                    rate: [vector(21), vector(24)],
                }
            });
            let row = &group[0];
            Spectrum {
                label: row[0],
                utc: row[2],
                hz: row[3].parse().unwrap(),
                valid: row[4].parse().unwrap(),
                bits,
                sites,
            }
        })
        .collect()
}

#[test]
fn phase_transport_predicts_a_probe_excluded_from_the_fit() {
    let rows = spectra(include_str!("spatial.csv"));
    assert_eq!(rows.len(), 341);
    let mut seen = BTreeSet::new();
    let mut windows = std::collections::BTreeMap::new();
    let mesh = Mesh::new(4, 0.125).unwrap();
    let mut direct: [Direct; 3] = Default::default();
    let mut refinements = refine::Replay::default();
    let mut scores: [Scores; 3] = Default::default();
    for Spectrum {
        label,
        utc,
        valid,
        bits,
        sites,
        ..
    } in rows
    {
        let ix = match label {
            "historical" => 0,
            "fresh" => 1,
            "independent" => 2,
            _ => panic!("unknown group"),
        };
        let window = (ix, utc);
        assert_eq!(*windows.entry(window).or_insert(valid), valid);
        // Each UTC window carries weight four, even when the four targets
        // select different frequencies from their respective training sites.
        direct[ix].add(&mesh, sites, f64::from(bits.count_ones()));
        for i in 0..4 {
            if bits & (1 << i) == 0 {
                continue;
            }
            // A given (UTC, target) must occur exactly once, even when the
            // dominant frequency differs between choices of training probes.
            assert!(seen.insert((utc, i)));
            let train = std::array::from_fn(|j| sites[if j < i { j } else { j + 1 }]);
            scores[ix].add(&train, sites[i]);
            if ix == 2 {
                refinements.add(&train, &sites[i]);
            }
        }
    }
    refinements.check();
    assert_eq!(windows.len(), 5 + 5 + 246);
    assert_eq!(seen.len(), windows.len() * 4);
    let valid: usize = windows
        .iter()
        .filter(|((ix, _), _)| *ix == 2)
        .map(|(_, v)| v)
        .sum();
    assert_eq!(valid, 55_940);
    // Pseudoinverse of the centred positions, computed separately in NumPy.
    let reference = [
        [1.37344564, 2.43462004, 0.09283775],
        [1.41823545, 2.26392523, 0.10817969],
        [2.65497825, 3.42291411, 0.17589806],
    ];
    for (sum, expected) in direct.into_iter().zip(reference) {
        let ratios = sum.ratios();
        println!("Faraday direct / reversed / magnetic divergence {ratios:?}");
        for (actual, external) in ratios.into_iter().zip(expected) {
            assert!((actual - external).abs() < 1e-7);
        }
    }
    // Independent SVD with time-dependent cubic orbit interpolation.
    let expected = [
        (20, [0.30374519, 0.29125972, 0.23787755, 0.42452494]),
        (20, [0.30497740, 0.32705478, 0.29468302, 0.45434174]),
        (984, [0.60926371, 0.54035140, 0.52323884, 0.74075063]),
    ];
    for (s, (count, reference)) in scores.into_iter().zip(expected) {
        assert_eq!(s.n, count);
        let ratios = s.errors.map(|v| (v / s.energy).sqrt());
        println!("{count} targets, mean / B phase / Faraday fit / reversed {ratios:?}");
        for (actual, external) in ratios.into_iter().zip(reference) {
            assert!((actual - external).abs() < 2e-4);
        }
    }
}
