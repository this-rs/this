#[path = "support/oracle.rs"]
mod oracle;
use this_physics::{Conclusion, material::Material, registry::Law, transfer::*};

const BUDGET: Budget = Budget {
    total: 2_000_000,
    kernels: 40,
};

fn optical(x: f64) -> Medium {
    Medium::Optical(Material {
        source: 17,
        revision: 1,
        density_per_m3: [3e26; 2],
        alpha_over_epsilon0_m3: [x * 1e-26; 2],
        band_nm: [480., 600.],
        wavelength_nm: 510.,
        transparent_isotropic: true,
    })
}

fn frame(data: &[(u16, f64, Medium)]) -> Frame {
    Frame {
        seconds: 0.25,
        tolerance_w: 0.002,
        zones: data
            .iter()
            .enumerate()
            .map(|(i, &(density, incoming_w, medium))| Zone {
                id: i as u32 + 1,
                revision: 1,
                density,
                incoming_w,
                medium,
            })
            .collect(),
    }
}

fn plates() -> Frame {
    frame(&[2, 8, 32, 96].map(|n| (n, 1., optical(0.04))))
}

// Held out from the optical fixture: different governing equation, zone
// order, powers, interaction counts and inputs. Same policy and tolerance.
fn bath() -> Frame {
    frame(
        &[
            (91, 0.8, 0.014),
            (3, 1.3, 0.018),
            (7, 1., 0.010),
            (24, 0.75, 0.021),
            (1, 1., 0.024),
        ]
        .map(|(n, p, u)| (n, p, Medium::Cooling { ntu: [u; 2] })),
    )
}

fn reference(z: Zone, endpoint: usize) -> f64 {
    z.incoming_w
        * match z.medium {
            Medium::Optical(m) => oracle::optical(
                m.density_per_m3[endpoint] * m.alpha_over_epsilon0_m3[endpoint] / 3.,
                z.density,
            ),
            Medium::Cooling { ntu } => oracle::cooling(ntu[endpoint], z.density),
        }
}

// Exhaustive *test-only* policy oracle, independent of forbidden tuples,
// native graph, and optimizer. Checks the declared conservative criterion.
fn cheapest(offers: &[[Offer; 2]], tol: f64) -> Option<u64> {
    (0..1usize << offers.len())
        .filter_map(|mask| {
            let mut cost = 0;
            let mut error = 0.;
            for (i, pair) in offers.iter().enumerate() {
                let o = pair[(mask >> i) & 1];
                cost += u64::from(o.cost);
                error += o.error_w;
            }
            (error <= tol).then_some(cost)
        })
        .min()
}

fn check(frame: &Frame, r: &Receipt) -> (f64, f64) {
    assert!(r.verify(frame, BUDGET.total));
    let t = r.transfer().unwrap();
    let plan = r.report().plan.as_ref().unwrap();
    assert!(plan.optimal);
    assert_eq!(Some(plan.cost), cheapest(r.offers(), frame.tolerance_w));
    assert_eq!(
        plan.usages.iter().map(|u| u.steps.len()).sum::<usize>(),
        frame.zones.len() + 1
    );
    let all_coarse: f64 = r.offers().iter().map(|options| options[0].error_w).sum();
    if all_coarse > frame.tolerance_w {
        assert_eq!(r.report().conclusion, Conclusion::Certain("refined".into()));
    } else {
        assert!(matches!(
            r.report().conclusion,
            Conclusion::Ambiguous { .. }
        ));
    }
    let mut l1 = 0.;
    let mut maximum: f64 = 0.;
    for (&z, b) in frame.zones.iter().zip(&t.balances) {
        assert_eq!(z, b.zone);
        let mut error: f64 = 0.;
        for endpoint in [0, 1] {
            let expected = reference(z, endpoint);
            let e = (b.outgoing_w - expected)
                .abs()
                .max((b.diverted_w - (z.incoming_w - expected)).abs());
            error = error.max(e);
        }
        assert!(error <= b.offer.error_w, "{error} > {:?}", b.offer);
        maximum = maximum.max(error);
        l1 += error;
        assert!(b.residual_w().abs() <= 1e-12 * z.incoming_w);
    }
    for endpoint in [0, 1] {
        let expected: f64 = frame
            .zones
            .iter()
            .map(|z| reference(*z, endpoint))
            .sum::<f64>()
            * frame.seconds;
        assert!((expected - t.outgoing_j).abs() <= t.error_j);
        assert!((t.incoming_j - expected - t.diverted_j).abs() <= t.error_j);
    }
    assert!(l1 <= frame.tolerance_w);
    assert!(l1 * frame.seconds <= t.error_j && t.error_j <= frame.tolerance_w * frame.seconds);
    assert!((t.incoming_j - t.outgoing_j - t.diverted_j).abs() <= 1e-12 * t.incoming_j);
    assert!(r.charged() <= BUDGET.total);
    (l1, maximum)
}

#[test]
fn metrics() {
    for (name, mut f) in [("optics", plates()), ("cooling", bath())] {
        for (strategy, tol) in [("coarse", 1.), ("fine", 1e-8)] {
            let baseline = Frame {
                tolerance_w: tol,
                ..f.clone()
            };
            let r = Bank::default().advance(&baseline, BUDGET).unwrap();
            let (error, _) = check(&baseline, &r);
            let plan = r.report().plan.as_ref().unwrap();
            let n = f.zones.len() as u64;
            if strategy == "coarse" {
                assert_eq!(plan.cost, 2 * n);
                assert!(error > f.tolerance_w);
            } else {
                assert_eq!(plan.cost, 5 * n);
                assert!(error < 1e-12);
            }
            println!(
                "case={name} baseline={strategy} L1_W={error:.12e} kernels={} charged={}",
                plan.cost,
                r.charged()
            );
        }
        let mut bank = Bank::default();
        for phase in ["cold", "repeat", "revision"] {
            if phase == "revision" {
                f.zones[1].revision += 1;
            }
            let r = bank.advance(&f, BUDGET).unwrap();
            let (error, max) = check(&f, &r);
            let t = r.transfer().unwrap();
            let p = r.report().plan.as_ref().unwrap();
            let hits = t.balances.iter().filter(|b| b.offer.cached).count();
            let n = f.zones.len();
            assert_eq!(
                hits,
                match phase {
                    "cold" => 0,
                    "repeat" => n,
                    _ => n - 1,
                }
            );
            let fine: Vec<_> = t
                .balances
                .iter()
                .filter(|b| {
                    matches!(
                        b.offer.method,
                        Method::Index(Law::LorentzLorenz) | Method::Exponential
                    )
                })
                .map(|b| b.zone.id)
                .collect();
            assert_eq!(
                fine,
                if name == "optics" {
                    vec![3, 4]
                } else {
                    vec![1, 4]
                }
            );
            println!(
                "case={name} phase={phase} refined={fine:?} hits={hits} kernels={} all_fine_cold={} charged={} native={:?}",
                p.cost,
                5 * n,
                r.charged(),
                r.report().work
            );
            println!(
                "L1_W={error:.12e} max_W={max:.12e} bound_W={:.12e} in_J={:.12e} out_J={:.12e} diverted_J={:.12e} residual_J={:.12e}",
                t.error_j / f.seconds,
                t.incoming_j,
                t.outgoing_j,
                t.diverted_j,
                t.incoming_j - t.outgoing_j - t.diverted_j
            );
            if phase == "cold" {
                assert!(p.cost < (5 * n) as u64);
                let exact = f.zones.iter().map(|z| reference(*z, 0)).sum::<f64>() * f.seconds;
                println!(
                    "oracle_out_J={exact:.12e} oracle_diverted_J={:.12e} error_J={:.12e} projection={:?}",
                    t.incoming_j - exact,
                    (exact - t.outgoing_j).abs(),
                    r.report().conclusion
                );
                for b in &t.balances {
                    println!(
                        "zone={} N={} method={:?} output_W={:.12e} oracle_W={:.12e} bound_W={:.12e}",
                        b.zone.id,
                        b.zone.density,
                        b.offer.method,
                        b.outgoing_w,
                        reference(b.zone, 0),
                        b.offer.error_w
                    );
                }
            }
        }
    }
}

#[test]
fn global_error_is_not_a_per_zone_threshold() {
    let mut f = frame(&[(10, 1., optical(0.04)); 2]);
    let mut bank = Bank::default();
    let r = bank.advance(&f, BUDGET).unwrap();
    check(&f, &r);
    assert!(r.offers().iter().all(|o| o[0].error_w < f.tolerance_w));
    assert!(r.offers().iter().map(|o| o[0].error_w).sum::<f64>() > f.tolerance_w);
    assert_eq!(r.report().plan.as_ref().unwrap().cost, 7);
    f.tolerance_w = 0.0001;
    let fine = bank.advance(&f, BUDGET).unwrap();
    check(&f, &fine);
    assert_eq!(
        fine.transfer()
            .unwrap()
            .balances
            .iter()
            .filter(|b| b.offer.cached)
            .count(),
        1
    );
    assert!(!r.verify(&f, BUDGET.total));
}

#[test]
fn a_conservative_mutant_can_still_send_energy_to_the_wrong_port() {
    let f = plates();
    let r = Bank::default().advance(&f, BUDGET).unwrap();
    let b = r.transfer().unwrap().balances[3];
    let wrong = Balance {
        outgoing_w: b.diverted_w,
        diverted_w: b.outgoing_w,
        ..b
    };
    assert!(wrong.residual_w().abs() < 1e-14);
    assert!((wrong.outgoing_w - reference(b.zone, 0)).abs() > b.offer.error_w);
    // Multiplying one-way transmissions omits all internal returns.
    let one = oracle::optical(0.04, 1);
    assert!((one.powi(96) - reference(b.zone, 0)).abs() > f.tolerance_w);
    // A dense zone cannot be replaced by one interaction at equal power.
    assert!((one - b.outgoing_w).abs() > f.tolerance_w);
}

#[test]
fn no_partial_publication_or_stale_reuse() {
    let mut bank = Bank::default();
    let mut f = plates();
    let first = bank.advance(&f, BUDGET).unwrap();
    check(&f, &first);
    let changed = bath();
    let tight = Budget {
        kernels: 15,
        ..BUDGET
    };
    let refused = bank.advance(&changed, tight).unwrap();
    assert_eq!(refused.transfer(), Err(Stop::Budget));
    assert!(refused.verify(&changed, BUDGET.total));
    assert!(matches!(
        bank.advance(&f, Budget { total: 0, ..BUDGET }),
        Err(Stop::Budget)
    ));
    let cut = bank
        .advance(
            &f,
            Budget {
                total: 132,
                ..BUDGET
            },
        )
        .unwrap();
    assert_eq!(cut.report().allowance(), 0);
    assert_eq!(cut.transfer(), Err(Stop::Unsettled));
    let reused = bank
        .advance(
            &f,
            Budget {
                kernels: 4,
                ..BUDGET
            },
        )
        .unwrap();
    assert_eq!(reused.report().plan.as_ref().unwrap().cost, 4);
    check(&f, &reused);
    f.seconds *= 2.;
    f.zones.reverse();
    let repeated = bank.advance(&f, BUDGET).unwrap();
    check(&f, &repeated);
    assert!(
        repeated
            .transfer()
            .unwrap()
            .balances
            .iter()
            .all(|b| b.offer.cached)
    );
    assert_eq!(
        repeated.transfer().unwrap().incoming_j,
        2. * first.transfer().unwrap().incoming_j
    );
    assert!(!first.verify(&f, BUDGET.total));
    for operation in 0..5 {
        let z = &mut f.zones[0];
        let Medium::Optical(ref mut m) = z.medium else {
            unreachable!()
        };
        match operation {
            0 => m.source += 1,
            1 => m.revision += 1,
            2 => m.wavelength_nm += 1.,
            3 => z.density -= 1,
            _ => z.incoming_w *= 0.5,
        }
        let r = bank.advance(&f, BUDGET).unwrap();
        check(&f, &r);
        assert!(!r.transfer().unwrap().balances[0].offer.cached);
    }
}

#[test]
fn error_floor_requires_better_input_and_invalid_domains_are_rejected() {
    let Medium::Optical(mut m) = optical(0.04) else {
        unreachable!()
    };
    m.density_per_m3 = [2.5e26, 3e26];
    for medium in [
        Medium::Optical(m),
        Medium::Cooling {
            ntu: [0.002, 0.007],
        },
    ] {
        let mut f = frame(&[(16, 1., medium)]);
        let mut bank = Bank::default();
        let r = bank.advance(&f, BUDGET).unwrap();
        assert_eq!(r.transfer(), Err(Stop::OutsideTolerance));
        assert!(r.verify(&f, BUDGET.total));
        f.tolerance_w = 0.2;
        check(&f, &bank.advance(&f, BUDGET).unwrap());
    }
    m.wavelength_nm = 900.;
    let mut duplicate = plates();
    duplicate.zones[1].id = 1;
    for f in [
        duplicate,
        frame(&[]),
        frame(&[(1, 1., optical(0.)); MAX_ZONES + 1]),
        frame(&[(129, 1., optical(0.04))]),
        frame(&[(0, 1., optical(0.04))]),
        frame(&[(1, f64::NAN, optical(0.04))]),
        frame(&[(1, f64::from_bits(1), Medium::Cooling { ntu: [0.01; 2] })]),
        frame(&[(1, 1., Medium::Optical(m))]),
        frame(&[(2, 1., Medium::Cooling { ntu: [0.05, 0.01] })]),
    ] {
        assert!(matches!(
            Bank::default().advance(&f, BUDGET),
            Err(Stop::InvalidInput)
        ));
    }
}

#[test]
fn held_out_density_and_contrast_sweep() {
    for n in [1, 3, 19, 64, 128] {
        for u in [0., 1e-8, 0.003, 0.027, 0.0499] {
            for medium in [optical(u), Medium::Cooling { ntu: [u, u] }] {
                let mut f = frame(&[(n, 1., medium)]);
                for tol in [1., 0.002, 1e-10, 2e-10] {
                    f.tolerance_w = tol;
                    let r = Bank::default().advance(&f, BUDGET).unwrap();
                    if matches!(medium, Medium::Cooling { .. }) && n == 128 && tol == 1e-10 {
                        // 128 local roundoff allowances plus the readout.
                        assert_eq!(r.transfer(), Err(Stop::OutsideTolerance));
                        assert!(r.verify(&f, BUDGET.total));
                    } else {
                        check(&f, &r);
                    }
                }
            }
        }
    }
}

#[test]
fn same_total_exchange_converges_as_contacts_are_subdivided() {
    let mut previous = None;
    for n in [8, 16, 32, 64, 128] {
        let u = 0.25 / f64::from(n);
        let mut f = frame(&[(n, 1., Medium::Cooling { ntu: [u; 2] })]);
        f.tolerance_w = 0.1;
        let r = Bank::default().advance(&f, BUDGET).unwrap();
        let (error, _) = check(&f, &r);
        assert_eq!(
            r.transfer().unwrap().balances[0].offer.method,
            Method::Euler
        );
        if let Some(old) = previous {
            assert!((1.99..2.04).contains(&(old / error)));
        }
        previous = Some(error);
    }
}

#[test]
fn full_frame_and_one_global_allowance() {
    let f = frame(&[(5, 1., optical(0.04)); MAX_ZONES]);
    let r = Bank::default().advance(&f, BUDGET).unwrap();
    check(&f, &r);
    // At most three coarse zones fit, regardless of ties or traversal order.
    assert_eq!(r.report().plan.as_ref().unwrap().cost, 31);
    assert!(!r.verify(&f, r.report().allowance() - 1));
    for total in [2190, 2300, 3000, 5000, 10000, 50000] {
        let r = Bank::default()
            .advance(&f, Budget { total, ..BUDGET })
            .unwrap();
        assert!(r.charged() <= total);
        if r.transfer().is_ok() {
            check(&f, &r);
        } else {
            assert_eq!(r.transfer(), Err(Stop::Unsettled));
        }
    }
}

#[test]
fn density_alone_cannot_choose_the_refined_region() {
    // At higher power, the sparse channel needs the finer description.
    let f = frame(&[(2, 10., optical(0.04)), (96, 0.01, optical(0.04))]);
    let r = Bank::default().advance(&f, BUDGET).unwrap();
    check(&f, &r);
    let balances = &r.transfer().unwrap().balances;
    assert_eq!(balances[0].offer.method, Method::Index(Law::LorentzLorenz));
    assert_eq!(balances[1].offer.method, Method::Index(Law::Dilute));
}

#[test]
fn weak_ports_survive_rounding_of_the_dominant_port() {
    // At x=1e-18 even the displayed index rounds to one. The reflected
    // fraction is tiny but representable. Compare each weak port directly.
    for x in [1e-9, 1e-18] {
        let f = frame(&[
            (1, 1., optical(x)),
            (128, 1., Medium::Cooling { ntu: [1e-18; 2] }),
        ]);
        let r = Bank::default().advance(&f, BUDGET).unwrap();
        assert!(r.verify(&f, BUDGET.total));
        let b = &r.transfer().unwrap().balances;
        let reflected = oracle::reflection(x, 1);
        assert!((b[0].diverted_w / reflected - 1.).abs() < 2e-9);
        // First term, with relative remainder bounded by 128u/2.
        assert!((b[1].diverted_w / 128e-18 - 1.).abs() < 1e-14);
    }
}
