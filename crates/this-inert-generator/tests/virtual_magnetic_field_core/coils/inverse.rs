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
const PIXEL_MT: f64 = 2. / (318.891304 - 61.329787);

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

fn fit_profile(train: &[(f64, f64)], fix_radius: bool) -> Result<[usize; 3], Failure> {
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
    minimize(
        [DIM, DIM, OFFSETS],
        upper,
        |[radius, spacing, centre], bound, clauses| {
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
        },
    )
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
    for (edges, reference) in [
        (&[0, 6, 12, 19, 25, 31][..], 0.003199235),
        (&[0, 10, 21, 31][..], 0.007577402),
    ] {
        let mut sq = 0.;
        let mut seen = [false; 31];
        for range in edges.windows(2) {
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
            let selected = fit_profile(&training, false).unwrap();
            let (pair, centre) = geometry(selected);
            let mut fold = 0.;
            for i in test.clone() {
                assert!(!seen[i]);
                seen[i] = true;
                let (z, y) = data[i];
                // Independent prediction via the vector potential and Yee curl.
                fold += (response(&pair, z - centre) - y).powi(2);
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
