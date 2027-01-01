//! Two independent coil experiments. See README.md for calibration, geometry
//! assumptions, digitization, attribution and the limited scope of these data.
use super::*;

const MU: f64 = 1.25663706212e-6;

struct Pair {
    radius: f64, // m
    separation: f64,
    turns: f64, // per coil
}

impl Pair {
    // SI vector potential per ampere of two thin coaxial loops. Integrate
    // dl / distance around each loop. No experimental field used as input.
    fn potential(&self, x: f64, y: f64, z: f64, axis: usize) -> f64 {
        const SEGMENTS: usize = 128;
        let da = TAU / SEGMENTS as f64;
        let mut sum = 0.;
        for k in 0..SEGMENTS {
            let (s, c) = (da * (k as f64 + 0.5)).sin_cos();
            let transverse = (x - self.radius * c).powi(2) + (y - self.radius * s).powi(2);
            let dl = self.radius * da * [-s, c][axis];
            for sign in [-0.5, 0.5] {
                sum += dl / (transverse + (z - sign * self.separation).powi(2)).sqrt();
            }
        }
        sum * MU * self.turns / (2. * TAU)
    }

    // One square in a transverse plane. Use the actual magnetic update in
    // Mesh::step as a discrete curl, not as a simulation of the apparatus.
    // E = -A per unit current ramp in a quasistatic gauge. Loading -A/dx
    // and dividing the increment by the Courant number gives B per ampere.
    // Only the edges bounding these faces contribute, no periodic wrapping.
    fn flux_per_ampere(&self, z: f64, side: f64, subdivisions: usize) -> f64 {
        let n = (subdivisions + 2).max(4);
        let dx = side / subdivisions as f64;
        let mesh = Mesh::new(n, 0.5 / n as f64).unwrap();
        let mut cells = vec![Cell::default(); n.pow(3)];
        let index = |i, j| i + n * j + n * n;
        for i in 1..=subdivisions + 1 {
            for j in 1..=subdivisions + 1 {
                let x = (i - 1) as f64 * dx - side / 2.;
                let y = (j - 1) as f64 * dx - side / 2.;
                cells[index(i, j)].e = [
                    -self.potential(x + dx / 2., y, z, 0) / dx,
                    -self.potential(x, y + dx / 2., z, 1) / dx,
                    0.,
                ];
            }
        }
        let next = mesh.step(&cells, &vec![[0.; 3]; cells.len()]).unwrap();
        let mut flux = 0.;
        for i in 1..=subdivisions {
            for j in 1..=subdivisions {
                flux += next[index(i, j)].b[2] * dx * dx;
            }
        }
        flux / (mesh.dt / mesh.h)
    }

    // Analytic axis field for convergence checks and the inverse search table.
    fn axis_field(&self, z: f64) -> f64 {
        let r2 = self.radius.powi(2);
        [-0.5, 0.5]
            .into_iter()
            .map(|s| {
                0.5 * MU * self.turns * r2 / (r2 + (z - s * self.separation).powi(2)).powf(1.5)
            })
            .sum()
    }
}

const HC: Pair = Pair {
    radius: 0.2623,
    separation: 0.2623,
    turns: 448.,
};

#[test]
fn coil_curl_converges_before_comparing_with_observations() {
    // Include off-centre points to avoid superconvergence at the midpoint.
    for z in [-0.15, 0.06, 0.12] {
        let reference = HC.axis_field(z);
        let mut previous = f64::INFINITY;
        for dx in [0.008, 0.004, 0.002, 0.001] {
            let actual = HC.flux_per_ampere(z, dx, 1) / dx.powi(2);
            let error = (actual - reference).abs();
            assert!(error < previous / 3.9);
            previous = error;
        }
        assert!(previous < 2e-9);
    }
}

fn measurements() -> Vec<(f64, f64)> {
    // Kim et al. (2022), Fig. 7 HC, blue markers. 1 A. No fitted scale or offset.
    let mut measured = vec![];
    for (i, row) in include_str!("kim_hc.csv").lines().skip(1).enumerate() {
        let mut values = row.split(',');
        let mm: i32 = values.next().unwrap().parse().unwrap();
        assert_eq!(mm, i as i32 * 10 - 150);
        let cx: f64 = values.next().unwrap().parse().unwrap();
        let cy: f64 = values.next().unwrap().parse().unwrap();
        let mt: f64 = values.next().unwrap().parse().unwrap();
        // Plot frame in pixels. Cross-check both the nominal x grid and mT conversion.
        let x_mm = 800. * (cx - 88.326531) / (470.797030 - 88.326531) - 400.;
        assert!((x_mm - f64::from(mm)).abs() < 0.5);
        assert!((mt - 2. * (318.891304 - cy) / (318.891304 - 61.329787)).abs() < 5.1e-7);
        assert!(values.next().is_none());
        assert!(mt.is_finite() && mt > 0.);
        measured.push((f64::from(mm) * 1e-3, mt));
    }
    assert_eq!(measured.len(), 31);
    measured
}

fn response(pair: &Pair, z: f64) -> f64 {
    let dx = 0.001;
    let pred = 1e3 * pair.flux_per_ampere(z, dx, 1) / dx.powi(2);
    assert!((pred - 1e3 * pair.axis_field(z)).abs() < 2e-6);
    pred
}

#[test]
fn compare_axial_profile_with_bell_gaussmeter() {
    let measured = measurements();
    let energy: f64 = measured.iter().map(|(_, mt)| mt * mt).sum();
    // Compare the measured-radius spacing assumption and the design spacing.
    for pair in [
        HC,
        Pair {
            separation: 0.2498,
            ..HC
        },
    ] {
        let (mut sq, mut peak, mut signed) = (0., 0_f64, 0.);
        for &(z, mt) in &measured {
            let pred = response(&pair, z);
            let err = pred - mt;
            sq += err * err;
            peak = peak.max(err.abs());
            signed += err;
        }
        let relative = (sq / energy).sqrt();
        println!(
            "spacing {} m: RMS {} mT, relative {relative}, peak {peak} mT, bias {} mT",
            pair.separation,
            (sq / 31.).sqrt(),
            signed / 31.
        );
        // Regression values, not instrument uncertainties or qualification limits.
        let reference = if pair.separation == HC.radius {
            0.00798930
        } else {
            0.02592403
        };
        assert!((relative - reference).abs() < 1e-7);
    }
}

#[test]
fn estimate_drive_current_and_predict_the_other_region() {
    // Separate inverse check. Use either the central third of the axis or
    // both outer thirds, then score only the complementary positions.
    let samples: Vec<_> = measurements()
        .into_iter()
        .map(|(z, mt)| (z.abs() <= 0.05, response(&HC, z), mt))
        .collect();
    for (central, reference, held_out) in [(true, 0.999205, 0.009200), (false, 0.991257, 0.008301)]
    {
        let (mut xy, mut xx) = (0., 0.);
        for &(inside, x, y) in &samples {
            if inside == central {
                xy += x * y;
                xx += x * x;
            }
        }
        let current = xy / xx;
        let (mut error, mut energy) = (0., 0.);
        for &(inside, x, y) in &samples {
            if inside != central {
                error += (x * current - y).powi(2);
                energy += y * y;
            }
        }
        let relative = (error / energy).sqrt();
        println!("central fit {central}, inferred {current} A, held-out relative error {relative}");
        assert!((current - reference).abs() < 2e-6);
        assert!((relative - held_out).abs() < 2e-6);
    }
}

const RAMPS: [(f64, f64, f64); 5] = [
    (4., 66.5, 10.),
    (5., 200., 25.),
    (1., 66.5, 40.),
    (5., 466.5, 58.),
    (3., 333.5, 71.),
];

#[test]
fn compare_flux_change_with_recorded_induction_voltage() {
    // LMU MAG IV, fixed pickup. Published readings (s, mA, mV), magnitudes.
    let drive = Pair {
        radius: 0.1395,
        separation: 0.1395,
        turns: 528.,
    };
    let area: f64 = 23.5e-4;
    let mutual = |n| 82_800. * drive.flux_per_ampere(0., area.sqrt(), n);
    let inductance = mutual(16);
    let uniform = 82_800. * area * drive.axis_field(0.);
    // The apparatus sketch shows a round pickup. Check the square of equal
    // area against a circular contour by axial symmetry (2 pi r A_phi).
    let radius = (2. * area / TAU).sqrt();
    let round = 82_800. * TAU * radius * drive.potential(radius, 0., 0., 1);
    assert!((round - 0.66207608).abs() < 1e-7);
    assert!((inductance - mutual(8)).abs() < 1e-5);
    println!("M = {inductance} H, circle = {round} H, centre approximation = {uniform} H");
    let (mut sq, mut energy, mut bias) = (0., 0., 0.);
    for (seconds, ma, mv) in RAMPS {
        let predicted = inductance * ma / seconds;
        let err = predicted - mv;
        println!("observed {mv} mV, predicted {predicted} mV");
        energy += mv * mv;
        sq += err * err;
        bias += err;
    }
    let relative = (sq / energy).sqrt();
    println!("voltage relative RMS {relative}, bias {} mV", bias / 5.);
    assert!((relative - 0.06134943).abs() < 1e-7);
}

#[path = "inverse.rs"]
mod inverse;

#[path = "scales.rs"]
mod scales;
