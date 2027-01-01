//! All 254 complete 300 ms windows of the 16 October 2015 MMS replay.
//! Regenerate with current.py. The optional quasi-neutral closures assume a
//! common local density for the two species. They cannot validate Gauss's law
//! for charge. All models use the same timestamps and unit gains.
use super::*;

// fi, fe are the separate time averages of density times velocity at one site.
// A common density multiplies the difference of the density-weighted velocities.
// Convert cm^-3 km/s times charge to nA/m^2 before averaging over the four sites.
fn currents(fi: V3, fe: V3, ni: f64, ne: f64) -> [V3; 4] {
    assert!(ni > 0. && ne > 0.);
    let du = sub(fi.map(|f| f / ni), fe.map(|f| f / ne));
    let common = |n: f64| du.map(|v| n * v);
    [sub(fi, fe), common(ne), common(ni), common((ne + ni) / 2.)]
        .map(|flux| flux.map(|v| v * CHARGE * 1e18))
}

#[derive(Default)]
struct Comparison {
    count: usize,
    energy: f64,
    residual: [f64; 4],
}

impl Comparison {
    fn record(&mut self, sample: &Sample) {
        self.count += 1;
        self.energy += norm2(sample.field);
        for (sum, j) in self.residual.iter_mut().zip(sample.particle) {
            *sum += norm2(sub(sub(sample.field, j), sample.displacement));
        }
    }

    fn check(&self, count: usize, reference: [f64; 4]) {
        assert_eq!(self.count, count);
        let ratios = self.residual.map(|x| (x / self.energy).sqrt());
        println!("{count} windows, raw / n_e / n_i / mean density: {ratios:?}");
        // The tolerance covers rounding the full-precision Python SVD results
        // and the CSV. Physical discrepancies are reported separately.
        for (ratio, target) in ratios.into_iter().zip(reference) {
            assert!((ratio - target).abs() < 1e-6);
        }
    }
}

struct Window {
    index: usize, // Original 300 ms index, including gaps in elapsed time.
    probes: [[f64; 20]; 4],
}

fn windows() -> Vec<Window> {
    let rows = include_str!("current.csv")
        .lines()
        .skip(1)
        .map(|row| row.split(',').collect::<Vec<_>>())
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 254 * 4);
    let mut windows = Vec::new();
    for group in rows.as_chunks::<4>().0 {
        let index = group[0][0].parse::<usize>().unwrap();
        assert!(index < 400 && windows.last().is_none_or(|w: &Window| w.index < index));
        let probes = std::array::from_fn(|i| {
            let row = &group[i];
            assert_eq!(row.len(), 22);
            assert_eq!(row[0].parse::<usize>().unwrap(), index);
            assert_eq!(row[1].parse::<usize>().unwrap(), i + 1);
            std::array::from_fn(|j| row[j + 2].parse::<f64>().unwrap())
        });
        windows.push(Window { index, probes });
    }
    windows
}

struct Sample {
    field: V3,
    displacement: V3,
    particle: [V3; 4],
}

// Pool equal-duration measurements at each site before forming the gradients
// and nonlinear density closures. The endpoint differences telescope in dE/dt.
fn sample(mesh: &Mesh, bins: &[Window]) -> Sample {
    assert_eq!(bins.last().unwrap().index - bins[0].index + 1, bins.len());
    let number =
        |i: usize, j: usize| bins.iter().map(|w| w.probes[i][j]).sum::<f64>() / bins.len() as f64;
    let vector = |column: usize| -> [V3; 4] {
        std::array::from_fn(|i| std::array::from_fn(|a| number(i, column + a)))
    };
    let r = vector(0);
    let (_, field, _, _) = local_yee(mesh, gradient(r, vector(3)), gradient(r, vector(6)));
    let displacement = mean(vector(9)).map(|v| v * EPSILON * 1e6);
    let (fi, fe) = (vector(12), vector(15));
    let sites = [0, 1, 2, 3].map(|i| currents(fi[i], fe[i], number(i, 18), number(i, 19)));
    let particle = [0, 1, 2, 3].map(|k| mean(sites.map(|variants| variants[k])));
    Sample {
        field,
        displacement,
        particle,
    }
}

#[test]
fn compare_measured_currents_and_quasi_neutral_closures() {
    let mesh = Mesh::new(4, 0.125).unwrap();
    let mut total = Comparison::default();
    let mut blocks: [Comparison; 5] = Default::default();
    let mut displacement_sq = 0.;
    let mut reversed_sq = 0.;
    for window in &windows() {
        let s = sample(&mesh, std::slice::from_ref(window));
        displacement_sq += norm2(s.displacement);
        reversed_sq += norm2(sub(sub(s.field, s.particle[1].map(|v| -v)), s.displacement));
        total.record(&s);
        // Keep elapsed time and rejected gaps: 80 original windows per 24 s block.
        blocks[window.index / 80].record(&s);
    }
    total.check(254, [0.47035583, 0.33311751, 0.34840927, 0.33922670]);
    assert!(((total.energy / 254.).sqrt() - 160.56115404).abs() < 1e-5);
    assert!(((displacement_sq / 254.).sqrt() - 8.19819259e-5).abs() < 1e-11);
    assert!(reversed_sq > total.residual[1]);
    let references = [
        (26, [0.55470697, 0.32684047, 0.37712619, 0.34870861]),
        (42, [0.67692901, 0.35990431, 0.40001299, 0.37727873]),
        (64, [0.52028928, 0.40802471, 0.42562680, 0.41451290]),
        (59, [0.41889778, 0.32237154, 0.32903451, 0.32491685]),
        (63, [0.50785625, 0.34277745, 0.36073330, 0.34940743]),
    ];
    for (block, (count, reference)) in blocks.iter().zip(references) {
        block.check(count, reference);
    }
}

#[test]
fn compare_ampere_integration_times_on_the_same_66_seconds() {
    let mesh = Mesh::new(4, 0.125).unwrap();
    let bins = windows();
    let mut totals: [Comparison; 3] = Default::default();
    // Start anew after each gap. Drop the incomplete 1.2 s tail of each
    // run at all three scales so every comparison uses the same 220 bins.
    let runs = bins.chunk_by(|a, b| b.index == a.index + 1);
    let mut run_count = 0;
    for run in runs {
        run_count += 1;
        for group in run.as_chunks::<4>().0 {
            for (total, width) in totals.iter_mut().zip([1, 2, 4]) {
                for interval in group.chunks_exact(width) {
                    total.record(&sample(&mesh, interval));
                }
            }
        }
    }
    assert_eq!(run_count, 34);
    // integration.py, fixed_1200, 300 / 600 / 1200 ms. Pin the field RMS as
    // well as the ratios so changes to the absolute scale remain observable.
    let references = [
        (
            220,
            161.99447,
            [0.47521385, 0.32751361, 0.34328210, 0.33376434],
        ),
        (
            110,
            149.25624,
            [0.48741308, 0.31262808, 0.33571573, 0.32271785],
        ),
        (
            55,
            134.91231,
            [0.49822580, 0.27642788, 0.30975622, 0.29178661],
        ),
    ];
    for (total, (count, field_rms, ratios)) in totals.iter().zip(references) {
        total.check(count, ratios);
        assert!(((total.energy / count as f64).sqrt() - field_rms).abs() < 1e-5);
    }
}
