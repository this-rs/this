//! Gradients from the four electric measurements. B enters only the scores.
use super::*;
use refine::{CHECK, search};
use this_inert_generator::descent::Limits;

// Three orthogonal contrasts of the four vertices. For a nondegenerate
// tetrahedron this is a basis for affine gradients, independent of the origin.
const S: [V3; 4] = [[1., 1., 1.], [1., -1., -1.], [-1., 1., -1.], [-1., -1., 1.]];

// Fit one scalar field on the six measured edges. The constant mode cancels.
// Each contrast is bounded in absolute value by half the observed range.
fn edges(field: [f64; 4]) -> Vec<V3> {
    let lo = field.into_iter().fold(f64::INFINITY, f64::min);
    let hi = field.into_iter().fold(f64::NEG_INFINITY, f64::max);
    let loss = |u: V3| {
        let residual: [f64; 4] = std::array::from_fn(|i| dot(u, S[i]) - field[i]);
        let mut sum = 0.;
        for (i, x) in residual.iter().enumerate() {
            for y in &residual[..i] {
                sum += (x - y).powi(2);
            }
        }
        sum
    };
    search([0.; 3], (hi - lo) / 2., loss, Limits::default()).unwrap()
}

fn affine(r: [V3; 4], e: [V3; 4]) -> [Gradient; CHECK.len()] {
    let basis = gradient(r, S);
    let path = [0, 1, 2].map(|c| edges(e.map(|v| v[c])));
    CHECK.map(|level| basis.map(|row| std::array::from_fn(|c| dot(row, path[c][level]))))
}

#[derive(Default)]
struct Errors {
    energy: V3,
    error: [V3; CHECK.len()],
}

impl Errors {
    fn add(&mut self, mesh: &Mesh, r: [V3; 4], e: [V3; 4], observed: V3, weight: f64) {
        let refined = affine(r, e);
        let exact = gradient(r, e);
        let faraday = |g| local_yee(mesh, g, [[0.; 3]; 3]).0;
        let direct = faraday(exact);
        self.energy[0] += weight * exact.map(norm2).iter().sum::<f64>();
        self.energy[1] += weight * norm2(direct);
        self.energy[2] += weight * norm2(observed);
        for (g, totals) in refined.into_iter().zip(&mut self.error) {
            let y = faraday(g);
            totals[0] += weight * (0..3).map(|d| norm2(sub(g[d], exact[d]))).sum::<f64>();
            totals[1] += weight * norm2(sub(y, direct));
            totals[2] += weight * norm2(sub(y, observed));
        }
    }
    fn ratios(&self) -> [V3; CHECK.len()] {
        self.error
            .map(|sums| std::array::from_fn(|j| (sums[j] / self.energy[j]).sqrt()))
    }
}

#[test]
fn six_edge_refinement_recovers_the_measured_affine_gradient() {
    let mesh = Mesh::new(4, 0.125).unwrap();
    let mut error = Errors::default();
    let mut count = 0;
    for row in spectra(include_str!("spatial.csv"))
        .into_iter()
        .filter(|s| s.label == "independent")
    {
        let r = row.sites.map(|s| s.r);
        let weight = f64::from(row.bits.count_ones());
        count += row.bits.count_ones();
        for part in 0..2 {
            let e = row.sites.map(|s| s.e[part]);
            let observed = mean(row.sites.map(|s| s.rate[part]));
            error.add(&mesh, r, e, observed, weight);
        }
    }
    assert_eq!(count, 984);
    // Independent spatial SVD and nearest-step rounding in the orthogonal basis.
    let reference = [
        [1., 1., 1.],
        [0.7369372452, 0.8627917421, 3.8077507969],
        [0.3327847724, 0.3891999247, 2.8091724384],
        [0.0837996595, 0.0977757266, 2.6892484927],
        [0.0052529621, 0.0060570044, 2.6561855903],
        [0.0000197882, 0.0000233136, 2.6549840345],
    ];
    for ((level, q), expected) in CHECK.into_iter().zip(error.ratios()).zip(reference) {
        println!("E edges level {level} gradient / curl / Faraday errors {q:?}");
        for (v, target) in q.into_iter().zip(expected) {
            assert!((v - target).abs() < 1e-7);
        }
    }
}

const DAYS: [&str; 5] = ["20151016", "20151104", "20151201", "20160201", "20160401"];
const WINDOWS: [usize; 5] = [60, 641, 60, 60, 60];
const PEAK: [f64; 5] = [
    16.61996681,
    2.29880717,
    82.31286105,
    15.06291058,
    12.16814841,
];

// Full-resolution replay of the scalar edge problems on all five days.
// The default tests use the original peaks and the compact five-day moments.
#[test]
#[ignore = "set MMS_GRADIENT_CSV to the --edges export of gradient.py"]
fn replay_all_measured_edges() {
    let path = std::env::var("MMS_GRADIENT_CSV").expect("missing gradient.py --edges export");
    let csv = std::fs::read_to_string(path).unwrap();
    let mesh = Mesh::new(4, 0.125).unwrap();
    let mut scores: [Errors; 5] = Default::default();
    let mut direct = [[0.; 2]; 5];
    let mut weights = std::collections::BTreeMap::new();
    let mut seen = BTreeSet::new();
    for line in csv.lines().skip(1) {
        let v: Vec<_> = line.split(',').collect();
        assert_eq!(v.len(), 47);
        let day = DAYS.iter().position(|&s| s == v[0]).unwrap();
        let weight: usize = v[4].parse().unwrap();
        assert!((1..=4).contains(&weight));
        assert!(seen.insert((day, v[1], v[2], v[3])));
        *weights.entry((day, v[1], v[2])).or_insert(0) += weight;
        let vector = |i: usize| std::array::from_fn(|a| v[i + a].parse::<f64>().unwrap());
        let positions = |col: usize| std::array::from_fn(|p| vector(col + 3 * p));
        let r = positions(5);
        for p in 0..2 {
            let e = positions(17 + 12 * p);
            let d = vector(41 + 3 * p);
            scores[day].add(&mesh, r, e, d, weight as f64);
            let raw = local_yee(&mesh, gradient(r, e), [[0.; 3]; 3]).0;
            direct[day][0] += weight as f64 * norm2(sub(raw, d));
            direct[day][1] += weight as f64 * norm2(d);
        }
    }
    assert!(weights.values().all(|&n| n == 4));
    for (j, day) in DAYS.iter().enumerate() {
        assert_eq!(weights.keys().filter(|k| k.0 == j).count(), WINDOWS[j]);
        let raw = (direct[j][0] / direct[j][1]).sqrt();
        assert!((raw - PEAK[j]).abs() < 1e-5);
        let ratios = scores[j].ratios();
        let last = ratios[CHECK.len() - 1];
        println!("E edges date {day} direct {raw} levels {CHECK:?} {ratios:?}");
        assert!(last[0] < 1e-4 && last[1] < 1e-4 && (last[2] - raw).abs() < 1e-4 * raw);
    }
}

// One common phase delay gradient per burst and band. No magnetic field,
// target, or peak selection enters this optimization. q is the sum of the
// local electric phase slopes, q2 the sum of their squared norms.
fn phase_slope(n: usize, q: V3, q2: f64) -> V3 {
    let count = n as f64;
    let step = (q2 / count).sqrt();
    let loss = |s| count * norm2(s) - 2. * dot(s, q);
    let path = search([0.; 3], step, loss, Limits::default()).unwrap();
    let slope = *path.last().unwrap();
    let exact = q.map(|v| v / count);
    assert!(norm2(sub(slope, exact)).sqrt() <= step / 32768.);
    slope
}

#[derive(Default)]
struct Comparison {
    weight: usize,
    energy: f64,
    errors: V3,
}

impl Comparison {
    fn score(&mut self, weight: usize, gram: &[f64], slope: V3) {
        // Upper triangle of inner products of D, raw and three columns of
        // -i 1000 omega (s x mean E). No assumption on the unknown amplitude.
        let [a, b, c] = slope;
        let choices = [[-1., 1., 0., 0., 0.], [-1., 0., a, b, c], [1., 0., a, b, c]];
        self.weight += weight;
        self.energy += gram[0];
        for (total, v) in self.errors.iter_mut().zip(choices) {
            let mut k = 0;
            for i in 0..5 {
                for j in i..5 {
                    *total += gram[k] * v[i] * v[j] * if i == j { 1. } else { 2. };
                    k += 1;
                }
            }
        }
    }
    fn ratios(&self) -> V3 {
        self.errors.map(|v| (v / self.energy).sqrt())
    }
}

#[test]
fn electric_phase_gradients_across_days() {
    let mut scores: [[Comparison; 3]; 5] = Default::default();
    let mut bands = std::collections::BTreeMap::new();
    let mut bursts = std::collections::BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut initial = Comparison::default();
    for line in include_str!("gradient.csv").lines().skip(1) {
        let v: Vec<_> = line.split(',').collect();
        assert_eq!(v.len(), 26);
        let day = DAYS.iter().position(|&s| s == v[0]).unwrap();
        let tag = v[1];
        let valid = v[2].parse::<usize>().unwrap();
        assert_eq!(*bursts.entry((day, tag)).or_insert(valid), valid);
        let low = v[3].parse::<usize>().unwrap();
        assert!(low.is_power_of_two() && low <= 16);
        let key = (day, tag, low);
        let n = v[4].parse::<usize>().unwrap();
        let q: V3 = std::array::from_fn(|a| v[5 + a].parse().unwrap());
        let q2 = v[8].parse().unwrap();
        let (_, slope) = *bands
            .entry(key)
            .or_insert_with(|| ((n, q, q2), phase_slope(n, q, q2)));
        assert_eq!(bands[&key].0, (n, q, q2));
        let label = ["peak", "all", "fixed"]
            .iter()
            .position(|&s| s == v[9])
            .unwrap();
        assert!(seen.insert((key, label)));
        let weight = v[10].parse::<usize>().unwrap();
        if label == 1 {
            assert_eq!(weight, n);
        }
        if label == 2 {
            assert_eq!(low, 2);
        }
        let gram: Vec<f64> = v[11..].iter().map(|s| s.parse().unwrap()).collect();
        scores[day][label].score(weight, &gram, slope);
        if day == 1 && tag.starts_with("07") && label == 0 {
            initial.score(weight, &gram, slope);
        }
    }
    assert_eq!(bursts.len(), 25);
    assert_eq!(bands.len(), 125);
    let mut support = [0; 5];
    for ((day, _), count) in bursts {
        support[day] += count;
    }
    assert_eq!(support, [13897, 145945, 13576, 13729, 14145]);
    assert_eq!(initial.weight, 984);
    println!("E phase original peaks {:?}", initial.ratios());
    assert!(
        norm2(sub(
            initial.ratios(),
            [2.654978255, 0.870631597, 1.281386291]
        )) < 1e-12
    );
    // Scores computed independently from complex arrays, without Gram matrices.
    let reference = [
        [1.51734058, 1.43787836, 1.38142920],
        [0.85830633, 0.93373005, 0.93291277],
        [2.33556079, 2.49722866, 2.12116058],
        [1.52443156, 1.42012112, 1.15535461],
        [1.00243061, 2.49596159, 8.70469942],
    ];
    for (i, day) in DAYS.into_iter().enumerate() {
        for (k, result) in scores[i].iter().enumerate() {
            assert_eq!(result.weight, WINDOWS[i] * [4, 59, 1][k]);
            let ratios = result.ratios();
            println!(
                "E phase {day} {} raw / phase / reversed {ratios:?}",
                ["peak", "all", "fixed"][k]
            );
            assert!((ratios[1] - reference[i][k]).abs() < 1e-6);
            if k == 0 {
                assert!((ratios[0] - PEAK[i]).abs() < 1e-5);
            }
        }
    }
}
