use this_inert_generator::descent::composition::{Conclusion, Session};
use this_physics::{
    Block, Prediction, Request, State,
    field::Mode,
    material::Material,
    quantum::{Axis, Spin},
    registry::{Law, Observable, catalogue},
    relativity::{Causal, Separation},
};

const STEPS: u64 = 1_000_000;
fn request(state: State, tolerance: f64) -> Request {
    Request {
        state,
        tolerance,
        max_cost: 4096,
    }
}

fn run(r: Request) -> Prediction {
    let receipt = r.solve(&mut Session::default(), STEPS).unwrap();
    let report = receipt.report();
    assert!(receipt.verify(r, STEPS));
    assert!(report.evidence().unwrap().is_some());
    let plan = report.plan.as_ref().unwrap();
    assert!(plan.optimal);
    assert_eq!(plan.order, [0, 1, 2]);
    assert_eq!(plan.usages[0].steps.len(), 3);
    assert!(report.work.greedy_steps + report.work.search_steps + report.work.proof_steps <= STEPS);
    assert!(report.work.checks <= STEPS);
    let p = receipt.prediction().unwrap();
    assert!(p.bounds.total() <= r.tolerance);
    assert!(plan.cost <= r.max_cost.into());
    p
}

fn refused(r: Request, reason: Block) {
    let receipt = r.solve(&mut Session::default(), STEPS).unwrap();
    assert!(receipt.verify(r, STEPS));
    assert_eq!(receipt.report().conclusion, Conclusion::Impossible);
    assert_eq!(receipt.prediction(), None);
    assert!(
        receipt
            .candidates()
            .iter()
            .any(|c| c.admissible == Err(reason))
    );
}

#[test]
fn refinement_is_local_to_the_requested_observable() {
    let spin = Spin {
        bloch: [0.6, 0., 0.8],
        axis: Axis::Z,
        angle: 2.,
    };
    let coarse = request(State::Spin(spin), 1e-4);
    let z = run(coarse);
    assert_eq!((z.law, z.value), (Law::Populations, 0.8));
    let state = State::Spin(Spin {
        axis: Axis::Y,
        ..spin
    });
    let exact = 0.6 * 2.0_f64.sin();
    for (tolerance, steps) in [
        (0.01, 16),
        (1e-3, 64),
        (1e-4, 256),
        (1e-6, 1024),
        (1e-7, 4096),
    ] {
        let r = request(state, tolerance);
        let y = run(r);
        assert_eq!(y.law, Law::Cayley(steps));
        assert!((y.value - exact).abs() <= y.bounds.total());
        refused(
            Request {
                max_cost: steps - 1,
                ..r
            },
            Block::Cost,
        );
    }
    refused(request(state, 1e-10), Block::Approximation);
    refused(
        request(
            State::Spin(Spin {
                bloch: [1., 1., 0.],
                ..spin
            }),
            1.,
        ),
        Block::Domain,
    );
}

#[test]
fn competing_methods_and_incomplete_search_do_not_become_facts() {
    let r = request(State::Clock(Separation { ct: 1., x: 1e-4 }), 1e-6);
    let mut session = Session::default();
    let first = r.solve(&mut session, STEPS).unwrap();
    assert!(
        matches!(first.report().conclusion,Conclusion::Ambiguous{ref values,..} if values.len()==2)
    );
    assert_eq!(first.prediction().unwrap().law, Law::Galilean);
    for steps in [0, 1] {
        let cut = r.solve(&mut session, steps).unwrap();
        assert_eq!(cut.report().conclusion, Conclusion::Unknown);
        assert!(cut.prediction().is_none());
    }
    let refined = Request {
        tolerance: 1e-10,
        ..r
    };
    let second = refined.solve(&mut session, STEPS).unwrap();
    assert_eq!(
        second.report().conclusion,
        Conclusion::Certain("Lorentz".into())
    );
    assert_eq!(second.prediction().unwrap().law, Law::Lorentz);
    assert!(!first.verify(refined, STEPS));
    assert!(!first.verify(r, STEPS - 1));
    assert!(first.verify(r, STEPS));
    assert!(
        Request {
            tolerance: f64::NAN,
            ..r
        }
        .solve(&mut session, STEPS)
        .is_err()
    );
}

#[test]
fn interval_inverse_boost_and_future_cone() {
    for (ct, x, kind) in [
        (5., 3., Causal::Timelike),
        (2., -2., Causal::Lightlike),
        (0., 0., Causal::Coincident),
        (1., 2., Causal::Spacelike),
    ] {
        let s = Separation { ct, x };
        assert_eq!(s.causal(), Some(kind));
        for b in [-0.99, -0.4, 0., 0.6, 0.99] {
            let t = s.boost(b).unwrap();
            let inverse = t.boost(-b).unwrap();
            assert!((inverse.x - x).abs() + (inverse.ct - ct).abs() < 1e-12);
            assert!((ct * ct - x * x - t.ct * t.ct + t.x * t.x).abs() < 1e-12);
            if matches!(kind, Causal::Timelike | Causal::Lightlike) {
                assert!(t.ct > 0.);
            }
        }
        let r = request(State::Clock(s), 1e-10);
        if kind == Causal::Timelike {
            let p = run(r);
            assert!((p.value - 4.).abs() <= p.bounds.total());
        } else {
            refused(r, Block::Domain);
        }
        assert!(s.boost(1.).is_none());
    }
    for x in [-0.99, 0., 0.5, 0.99] {
        let p = run(request(State::Clock(Separation { ct: 1., x }), 1e-11));
        assert!((p.value - (1. - x * x).sqrt()).abs() <= p.bounds.total());
    }
    refused(
        request(State::Clock(Separation { ct: -1., x: 0. }), 1.),
        Block::Domain,
    );
}

#[test]
fn circular_clock_and_classical_limit() {
    for u in [1e-12, 1e-7, 0.1, 0.16] {
        let p = run(request(State::Orbit { compactness: u }, 1e-10));
        assert!((p.value - (1. - 3. * u).sqrt()).abs() <= p.bounds.total());
        if u < 1e-6 {
            assert!((p.value - 1. + 1.5 * u).abs() < 1e-12);
        }
    }
    for u in [0., 1. / 6., 0.4, f64::INFINITY] {
        refused(request(State::Orbit { compactness: u }, 1.), Block::Domain);
    }
}

const SAMPLE: Material = Material {
    source: 71,
    revision: 1,
    density_per_m3: [3e25, 3e25],
    alpha_over_epsilon0_m3: [1e-28, 1e-28],
    band_nm: [450., 650.],
    wavelength_nm: 500.,
    transparent_isotropic: true,
};

#[test]
fn constitutive_interval_and_provenance() {
    let vacuum = Material {
        density_per_m3: [0., 0.],
        ..SAMPLE
    };
    assert_eq!(run(request(State::Optics(vacuum), 1e-9)).value, 1.);
    let r = request(State::Optics(SAMPLE), 1e-9);
    let linear = run(Request {
        tolerance: 1e-5,
        ..r
    });
    assert_eq!(linear.law, Law::Dilute);
    let p = run(r);
    assert_eq!(p.law, Law::LorentzLorenz);
    assert!((p.value - linear.value).abs() <= linear.bounds.total());
    let sq = p.value * p.value;
    assert!(((sq - 1.) / (sq + 2.) - 0.001).abs() < 1e-14);
    let band = Material {
        density_per_m3: [2.9e25, 3.1e25],
        ..SAMPLE
    };
    let b = run(request(State::Optics(band), 1e-4));
    for n in band.density_per_m3 {
        let endpoint = run(request(
            State::Optics(Material {
                density_per_m3: [n, n],
                ..band
            }),
            1e-10,
        ));
        assert!((endpoint.value - b.value).abs() <= b.bounds.total());
    }
    refused(request(State::Optics(band), 1e-6), Block::InputUncertainty);
    for invalid in [
        Material {
            transparent_isotropic: false,
            ..SAMPLE
        },
        Material {
            wavelength_nm: 700.,
            ..SAMPLE
        },
        Material {
            density_per_m3: [1e29, 2e29],
            ..SAMPLE
        },
        Material {
            source: 0,
            ..SAMPLE
        },
        Material {
            band_nm: [f64::NAN, 600.],
            ..SAMPLE
        },
    ] {
        refused(request(State::Optics(invalid), 1.), Block::Domain);
    }
    let mut session = Session::default();
    let receipt = r.solve(&mut session, STEPS).unwrap();
    let repeated = r.solve(&mut session, STEPS).unwrap();
    assert!(repeated.report().work.reused > 0);
    assert!(repeated.verify(r, STEPS));
    for sample in [
        Material {
            revision: 2,
            ..SAMPLE
        },
        Material {
            source: 72,
            ..SAMPLE
        },
    ] {
        let changed = Request {
            state: State::Optics(sample),
            ..r
        };
        assert!(!receipt.verify(changed, STEPS));
        assert_eq!(
            changed.solve(&mut session, STEPS).unwrap().prediction(),
            Some(p)
        );
    }
}

#[test]
fn periodic_stencil_continuum_and_ladder() {
    let scalar = State::Field(Mode::Scalar { k: 1, mass: 2. });
    let mut prev = None;
    for tol in [0.02, 0.001, 0.0001, 0.00001] {
        let p = run(request(scalar, tol));
        let Law::Scalar(n) = p.law else { panic!() };
        // Independent real-space periodic second difference on a cosine.
        let h = std::f64::consts::TAU / n as f64;
        let f = |i: u32| (i as f64 * h).cos();
        let stencil = 4. * f(0) - (f(n - 1) - 2. * f(0) + f(1)) / (h * h);
        assert!((stencil - p.value).abs() < 1e-10);
        let err = (p.value - 5.).abs();
        assert!(err <= p.bounds.total());
        if let Some(old) = prev {
            assert!((15.8..16.2).contains(&(old / err)));
        }
        prev = Some(err);
    }
    let energy = |occupation| {
        run(request(
            State::Field(Mode::Tensor { k: 1, occupation }),
            0.0001,
        ))
    };
    let ground = energy(0);
    let first = energy(1);
    assert!((ground.value - 0.5).abs() <= ground.bounds.total());
    assert!(
        (first.value - ground.value - 1.).abs() <= ground.bounds.total() + first.bounds.total()
    );
    for m in [
        Mode::Tensor {
            k: 1,
            occupation: 17,
        },
        Mode::Scalar { k: 33, mass: 0. },
        Mode::Scalar { k: 0, mass: 1. },
    ] {
        refused(request(State::Field(m), 1.), Block::Domain);
    }
    let high = request(State::Field(Mode::Scalar { k: 8, mass: 0. }), 100.);
    assert_eq!(run(high).law, Law::Scalar(64)); // k=8 is Nyquist for 16 cells
}

#[test]
fn contracts_have_an_oracle_and_native_units() {
    let mut seen = std::collections::BTreeSet::new();
    for c in catalogue() {
        assert!(seen.insert(format!("{:?}", c.law)));
        assert!(c.version > 0 && c.cost > 0);
        for key in [
            c.oracle,
            c.validity,
            c.boundary,
            c.invariant,
            c.input,
            c.intermediate,
            c.observable.port(),
        ] {
            assert!(!key.is_empty());
        }
    }
    assert_eq!(seen.len(), 20);
}

#[test]
fn separate_model_numerics_and_calibration_in_native_repairs() {
    use this_inert_generator::resolve::{Limits, Status};
    use this_physics::diagnosis::Datum;
    let r = request(State::Clock(Separation { ct: 5., x: 3. }), 1e-8);
    let receipt = r.solve(&mut Session::default(), STEPS).unwrap();
    // Two synthetic fixtures, no real instrument claim.
    let reference = Datum {
        source: 1,
        revision: 1,
        observable: Observable::ProperLengthMetres,
        value: 4.,
        radius: 1e-12,
    };
    let measurement = Datum {
        source: 2,
        value: 4.2,
        radius: 0.01,
        ..reference
    };
    let d = receipt
        .diagnose(reference, measurement, Limits::QUICK)
        .unwrap();
    assert!(d.answer.matches_theory(&d.theory));
    let revised = receipt
        .diagnose(
            reference,
            Datum {
                revision: 2,
                ..measurement
            },
            Limits::QUICK,
        )
        .unwrap();
    assert!(!d.answer.matches_theory(&revised.theory));
    assert!(
        receipt
            .diagnose(
                reference,
                Datum {
                    source: u64::MAX,
                    revision: u64::MAX,
                    ..measurement
                },
                Limits::QUICK
            )
            .is_ok()
    );
    assert_eq!(d.answer.status(), Status::Conflict);
    assert!(d.answer.conflict().unwrap().proof.is_some());
    let repairs: Vec<_> = d
        .answer
        .repairs()
        .iter()
        .filter(|r| r.cost == 1)
        .map(|r| d.theory.describe(r.give_up[0]))
        .collect();
    assert_eq!(repairs.len(), 2);
    assert!(repairs.iter().any(|s| s.contains("local_model_applies")));
    assert!(repairs.iter().any(|s| s.contains("measurement_calibrated")));
    let wide = Datum {
        radius: 0.21,
        ..measurement
    };
    assert_eq!(
        receipt
            .diagnose(reference, wide, Limits::QUICK)
            .unwrap()
            .answer
            .status(),
        Status::Consistent
    );
    let mutant = Datum {
        value: 3.9,
        ..reference
    };
    let loose = Datum {
        radius: 0.5,
        ..measurement
    };
    let d = receipt.diagnose(mutant, loose, Limits::QUICK).unwrap();
    assert_eq!(d.answer.status(), Status::Conflict);
    assert!(d.answer.repairs().iter().any(|r| {
        d.theory
            .describe(r.give_up[0])
            .contains("approximation_within_bounds")
    }));
    assert!(
        receipt
            .diagnose(
                reference,
                Datum {
                    observable: Observable::ProperRate,
                    ..measurement
                },
                Limits::QUICK
            )
            .is_err()
    );
    assert!(
        receipt
            .diagnose(reference, reference, Limits::QUICK)
            .is_err()
    );
}
