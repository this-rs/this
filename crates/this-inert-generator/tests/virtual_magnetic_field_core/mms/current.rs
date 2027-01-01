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
    fn record(&mut self, field: V3, errors: [f64; 4]) {
        self.count += 1;
        self.energy += norm2(field);
        for (sum, error) in self.residual.iter_mut().zip(errors) {
            *sum += error;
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

#[test]
fn compare_measured_currents_and_quasi_neutral_closures() {
    let mesh = Mesh::new(4, 0.125).unwrap();
    let rows = include_str!("current.csv")
        .lines()
        .skip(1)
        .map(|row| row.split(',').collect::<Vec<_>>())
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 254 * 4);
    let mut total = Comparison::default();
    let mut blocks: [Comparison; 5] = Default::default();
    let mut displacement_sq = 0.;
    let mut reversed_sq = 0.;
    let mut previous = None;
    for group in rows.as_chunks::<4>().0 {
        let window: usize = group[0][0].parse().unwrap();
        assert!(window < 400 && previous.is_none_or(|k| k < window));
        previous = Some(window);
        for (i, row) in group.iter().enumerate() {
            assert_eq!(row.len(), 22);
            assert_eq!(row[0].parse::<usize>().unwrap(), window);
            assert_eq!(row[1].parse::<usize>().unwrap(), i + 1);
        }
        let number = |i: usize, j: usize| group[i][j].parse::<f64>().unwrap();
        let vector = |column: usize| -> [V3; 4] {
            std::array::from_fn(|i| std::array::from_fn(|a| number(i, column + a)))
        };
        let r = vector(2);
        let (_, jc, _, _) = local_yee(&mesh, gradient(r, vector(5)), gradient(r, vector(8)));
        let displacement = mean(vector(11)).map(|v| v * EPSILON * 1e6);
        displacement_sq += norm2(displacement);
        let (fi, fe) = (vector(14), vector(17));
        let sites = [0, 1, 2, 3].map(|i| currents(fi[i], fe[i], number(i, 20), number(i, 21)));
        let particle = [0, 1, 2, 3].map(|k| mean(sites.map(|variants| variants[k])));
        let errors = particle.map(|j| norm2(sub(sub(jc, j), displacement)));
        reversed_sq += norm2(sub(sub(jc, particle[1].map(|v| -v)), displacement));
        total.record(jc, errors);
        // Keep elapsed time and rejected gaps: 80 original windows per 24 s block.
        blocks[window / 80].record(jc, errors);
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
