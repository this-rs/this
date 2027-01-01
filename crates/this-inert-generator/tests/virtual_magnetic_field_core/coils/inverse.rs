//! Checked finite calibration on disjoint positions and disjoint current ramps.
//! The proof covers the stated finite table and objective, not the apparatus.
use super::*;
use this_inert_generator::cdcl_open::{self, Options, Witness};
use this_inert_generator::resolve::Limits;

type Clauses = Vec<Vec<i32>>;

#[derive(Debug, PartialEq)]
enum Failure {
    Infeasible,
    Ambiguous,
    Unverified,
}

// One hot variable per physical parameter. Each calibration constraint may
// depend on multiple parameters. The application never supplies a winner.
fn minimize<const N: usize>(
    sizes: [usize; N],
    upper: u32,
    encode: impl Fn(&[Vec<i32>; N], u32, &mut Clauses),
) -> Result<[usize; N], Failure> {
    let mut vars = 0;
    let axes = sizes.map(|size| {
        (0..size)
            .map(|_| {
                vars += 1;
                vars
            })
            .collect::<Vec<i32>>()
    });
    let solve = |bound, exclude: Option<[usize; N]>| -> Result<Option<[usize; N]>, Failure> {
        let mut clauses = Vec::new();
        for axis in &axes {
            clauses.push(axis.clone());
            for (i, &v) in axis.iter().enumerate() {
                for &w in &axis[..i] {
                    clauses.push(vec![-v, -w]);
                }
            }
        }
        encode(&axes, bound, &mut clauses);
        if let Some(selected) = exclude {
            clauses.push((0..N).map(|i| -axes[i][selected[i]]).collect());
        }
        let options = Options {
            proof_literals: 1_000_000,
            ..Options::default()
        };
        let limits = Limits::DEFAULT;
        let result = cdcl_open::solve(vars as usize, &clauses, limits.search, options)
            .map_err(|_| Failure::Unverified)?;
        match result.witness {
            Witness::Model(model) if cdcl_open::model_satisfies(&clauses, &[], &model) => {
                Ok(Some(std::array::from_fn(|i| {
                    axes[i]
                        .iter()
                        .position(|&lit| model[lit as usize - 1])
                        .unwrap()
                })))
            }
            Witness::Refuted {
                core,
                lemmas: Some(log),
            } if core.is_empty()
                && cdcl_open::rup_refutes(vars as usize, &clauses, &core, &log, limits.checks)
                    == Some(true) =>
            {
                Ok(None)
            }
            _ => Err(Failure::Unverified),
        }
    };
    let mut best = solve(upper, None)?.ok_or(Failure::Infeasible)?;
    let (mut low, mut high) = (0, upper);
    while low < high {
        let mid = low + (high - low) / 2;
        if let Some(choice) = solve(mid, None)? {
            best = choice;
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    // Binary search has refuted high-1 unless the optimum is zero.
    // Block the winning tuple to avoid silently breaking an optimum tie.
    if solve(high, Some(best))?.is_some() {
        return Err(Failure::Ambiguous);
    }
    Ok(best)
}

#[test]
fn no_prediction_when_geometry_or_optimum_is_unresolved() {
    let unconstrained = minimize([2], 5, |_, _, _| {});
    assert_eq!(unconstrained, Err(Failure::Ambiguous));
    let impossible = minimize([2], 5, |[axis], _, clauses| {
        clauses.push(vec![axis[0]]);
        clauses.push(vec![axis[1]]);
    });
    assert_eq!(impossible, Err(Failure::Infeasible));
    let joint = minimize([2, 2], 10, |[a, b], bound, clauses| {
        clauses.push(vec![-a[0], b[1]]);
        clauses.push(vec![a[0]]);
        if bound < 3 {
            clauses.push(vec![b[0]]);
        }
    });
    assert_eq!(joint, Ok([0, 1]));
}

const DIM: usize = 51;
const OFFSETS: usize = 21;
pub(super) const PIXEL_MT: f64 = 2. / (318.891304 - 61.329787);

fn geometry([r, d, c]: [usize; 3]) -> (Pair, f64) {
    (
        Pair {
            radius: (249.8 + 0.5 * r as f64) * 1e-3,
            separation: (249.8 + 0.5 * d as f64) * 1e-3,
            turns: 448.,
        },
        (0.5 * c as f64 - 5.) * 1e-3,
    )
}

#[derive(Debug, PartialEq)]
struct Profile {
    best: [usize; 3],
    feasible: Vec<[usize; 3]>,
}

impl Profile {
    // All compatible coils, with no RMS cut beyond the per-reading cap.
    // The midpoint minimizes the largest possible error relative to these
    // predictions at this position. It need not describe one physical pair.
    fn interval(&self, x: f64) -> [f64; 2] {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for &choice in &self.feasible {
            let (pair, centre) = geometry(choice);
            let b = response(&pair, x - centre);
            lo = lo.min(b);
            hi = hi.max(b);
        }
        assert!(lo <= hi && lo.is_finite() && hi.is_finite());
        [lo, hi]
    }
}

fn fit_profile(train: &[(f64, f64)], fix_radius: bool) -> Result<Profile, Failure> {
    assert!(!train.is_empty());
    // Cache the axial Biot-Savart response. For each radius/spacing pair,
    // admissible centres must satisfy BOTH the per-reading cap and RMS bound.
    // Keep these as distinct constraints in the solver.
    let mut rows = Vec::with_capacity(DIM * DIM);
    for r in 0..DIM {
        for d in 0..DIM {
            let losses: [(f64, f64); OFFSETS] = std::array::from_fn(|c| {
                let (pair, centre) = geometry([r, d, c]);
                let (mut peak, mut sum) = (0_f64, 0.);
                for &(x, y) in train {
                    let e = 1e3 * pair.axis_field(x - centre) - y;
                    peak = peak.max(e.abs());
                    sum += e * e;
                }
                (peak, (sum / train.len() as f64).sqrt())
            });
            rows.push(losses);
        }
    }
    // One score unit is 0.01 nT, a numerical resolution only.
    let upper = (PIXEL_MT * 1e8).ceil() as u32;
    let sizes = [DIM, DIM, OFFSETS];
    let encode = |[radius, spacing, centre]: &[Vec<i32>; 3], bound: u32, clauses: &mut Clauses| {
        if fix_radius {
            let built = (DIM - 1) / 2;
            assert!((geometry([built, 0, 0]).0.radius - HC.radius).abs() < 1e-12);
            clauses.push(vec![radius[built]]);
        }
        for (i, losses) in rows.iter().enumerate() {
            let guard = [-radius[i / DIM], -spacing[i % DIM]];
            let mut cap = guard.to_vec();
            let mut rms = guard.to_vec();
            for (&z, &(peak, score)) in centre.iter().zip(losses) {
                if peak <= PIXEL_MT {
                    cap.push(z);
                }
                if score * 1e8 <= f64::from(bound) {
                    rms.push(z);
                }
            }
            if cap.len() == 2 || rms.len() == 2 {
                clauses.push(guard.to_vec());
            } else {
                clauses.push(cap);
                clauses.push(rms);
            }
        }
    };
    let best = minimize(sizes, upper, encode)?;
    let mut feasible = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if fix_radius && i / DIM != (DIM - 1) / 2 {
            continue;
        }
        for (c, &(peak, _)) in row.iter().enumerate() {
            if peak <= PIXEL_MT {
                feasible.push([i / DIM, i % DIM, c]);
            }
        }
    }
    assert!(feasible.contains(&best));
    // The upper RMS bound is redundant under the peak cap. Block every
    // enumerated triple and require a checked refutation of the remainder.
    // As a positive control, leaving out one block must recover that triple.
    let remaining = |blocked: &[[usize; 3]]| {
        minimize(sizes, 0, |axes, _, clauses| {
            encode(axes, upper, clauses);
            let [radius, spacing, centre] = axes;
            for &[r, d, c] in blocked {
                clauses.push(vec![-radius[r], -spacing[d], -centre[c]]);
            }
        })
    };
    if remaining(&feasible) != Err(Failure::Infeasible)
        || remaining(&feasible[1..]) != Ok(feasible[0])
    {
        return Err(Failure::Unverified);
    }
    Ok(Profile { best, feasible })
}

#[test]
fn calibrated_geometry_predicts_unseen_spatial_blocks() {
    let data = measurements();
    let mut energy = 0.;
    let mut raw = 0.;
    for &(z, y) in &data {
        energy += y * y;
        raw += (response(&HC, z) - y).powi(2);
    }
    // Adjacent positions stay together. The second partition stresses
    // extrapolation on much larger missing regions.
    for (edges, counts, reference, mid_reference, max_ut, inside) in [
        (
            &[0, 6, 12, 19, 25, 31][..],
            &[79, 23, 39, 23, 233][..],
            0.003199235,
            0.002502772,
            11.465247,
            25,
        ),
        (
            &[0, 10, 21, 31][..],
            &[105, 53, 360][..],
            0.007577402,
            0.004358959,
            18.412336,
            29,
        ),
    ] {
        let mut sq = 0.;
        let (mut mid_sq, mut peak, mut covered) = (0., 0_f64, 0);
        let mut seen = [false; 31];
        for (range, &count) in edges.windows(2).zip(counts) {
            let test = range[0]..range[1];
            let training: Vec<_> = data
                .iter()
                .enumerate()
                .filter(|(i, _)| !test.contains(i))
                .map(|(_, v)| *v)
                .collect();
            // A one-pixel cap cannot be met with the reported radius on this
            // finite grid. Require a checked refutation before relaxing it.
            assert_eq!(fit_profile(&training, true), Err(Failure::Infeasible));
            let profile = fit_profile(&training, false).unwrap();
            assert_eq!(profile.feasible.len(), count);
            let (pair, centre) = geometry(profile.best);
            let mut fold = 0.;
            for i in test.clone() {
                assert!(!seen[i]);
                seen[i] = true;
                let (z, y) = data[i];
                // Independent prediction via the vector potential and Yee curl.
                let best = response(&pair, z - centre);
                fold += (best - y).powi(2);
                let [lo, hi] = profile.interval(z);
                assert!((lo..=hi).contains(&best));
                let error = lo.midpoint(hi) - y;
                mid_sq += error * error;
                peak = peak.max(error.abs());
                covered += i32::from((lo..=hi).contains(&y));
            }
            println!(
                "held {test:?} R,d,c mm {:?}, RMS {} uT",
                [pair.radius, pair.separation, centre].map(|x| x * 1e3),
                (fold / test.len() as f64).sqrt() * 1e3
            );
            sq += fold;
        }
        assert!(seen.into_iter().all(|v| v));
        assert!(((sq / energy).sqrt() - reference).abs() < 1e-7);
        assert!(sq < raw);
        let mid = (mid_sq / energy).sqrt();
        assert!((mid - mid_reference).abs() < 1e-8);
        assert!((peak * 1e3 - max_ut).abs() < 1e-5);
        assert_eq!(covered, inside);
        println!(
            "midpoint {mid}, max {} uT, {covered}/31 within bounds",
            peak * 1e3
        );
        println!(
            "{} folds: raw {}, calibrated {}",
            edges.len() - 1,
            (raw / energy).sqrt(),
            (sq / energy).sqrt()
        );
    }
}

#[test]
fn fixed_radius_refutation_does_not_extend_beyond_the_catalogue() {
    // When the first ten observations are withheld, a spacing between
    // adjacent grid values (262.8 and 263.3 mm) restores feasibility.
    let pair = Pair {
        separation: 0.263,
        ..HC
    };
    let peak = measurements()[10..]
        .iter()
        .map(|&(x, y)| (1e3 * pair.axis_field(x + 0.003) - y).abs())
        .fold(0_f64, f64::max);
    assert!((0.981..0.983).contains(&(peak / PIXEL_MT)));
}

#[test]
fn predict_each_ramp_from_the_other_four() {
    // Published estimates of slope reading error (mA/s), voltage error 1 mV.
    let slope_error = [1.7, 1.5, 8., 2.1, 4.];
    let mutual = |i: usize| 0.550 + i as f64 * 0.001;
    let (mut sq, mut energy) = (0., 0.);
    for (held, &(seconds, ma, mv)) in RAMPS.iter().enumerate() {
        let [index] = minimize([201], 10_000_000, |[m], bound, clauses| {
            // Each training ramp independently constrains the same M.
            for (j, &(s, i, v)) in RAMPS.iter().enumerate() {
                if j == held {
                    continue;
                }
                let compatible = m
                    .iter()
                    .enumerate()
                    .filter_map(|(k, &lit)| {
                        let predicted = mutual(k) * i / s;
                        let scale = 1_f64.hypot(mutual(k) * slope_error[j]);
                        ((predicted - v).abs() * 1e6 <= f64::from(bound) * scale).then_some(lit)
                    })
                    .collect();
                clauses.push(compatible);
            }
        })
        .unwrap();
        let mv_hat = mutual(index) * ma / seconds;
        println!(
            "ramp {} M {} H observed {mv} predicted {mv_hat} mV",
            held + 1,
            mutual(index)
        );
        sq += (mv_hat - mv).powi(2);
        energy += mv * mv;
    }
    println!("held-out voltage relative RMS {}", (sq / energy).sqrt());
    assert!(((sq / energy).sqrt() - 0.02970846).abs() < 1e-7);
}
