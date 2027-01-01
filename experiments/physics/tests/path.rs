use this_physics::{
    path::{Contact, PathReceipt, Power, ThermalPath},
    transfer::{Bank, Budget, Method, Stop},
};

const LIMIT: Budget = Budget {
    total: 2_000_000,
    kernels: 40,
};

fn contact(id: u32, density: u16, u: f64) -> Contact {
    Contact {
        id,
        revision: 1,
        density,
        ntu: [u; 2],
    }
}

fn path(stages: Vec<Contact>) -> ThermalPath {
    ThermalPath {
        stages,
        inlet: Power {
            watts: 1.,
            radius_w: 0.,
        },
        seconds: 0.25,
        tolerance_w: 1e-8,
    }
}

// Integral over the whole path, independent of the discrete fold. Exercise
// every corner of the rectangular input, including both inlet extremes.
fn check(p: &ThermalPath, r: &PathReceipt) {
    assert!(r.verify(p, LIMIT.total));
    assert!(r.charged() <= LIMIT.total);
    assert!(r.outlet().radius_w <= p.tolerance_w);
    assert_eq!(r.error_j(), r.outlet().radius_w * p.seconds);
    for mask in 0..(1usize << p.stages.len()) {
        let exponent: f64 = p
            .stages
            .iter()
            .enumerate()
            .map(|(i, s)| f64::from(s.density) * s.ntu[(mask >> i) & 1])
            .sum();
        for sign in [-1., 1.] {
            let input = p.inlet.watts + sign * p.inlet.radius_w;
            let outlet = input * (-exponent).exp();
            assert!((r.outlet().watts - outlet).abs() <= r.outlet().radius_w);
            assert!((r.heat_j() - (input - outlet) * p.seconds).abs() <= r.error_j());
        }
    }
    assert!(
        ((p.inlet.watts - r.outlet().watts) * p.seconds - r.heat_j()).abs()
            <= 1e-12 * p.inlet.watts * p.seconds
    );
}

#[test]
fn the_next_observation_cannot_erase_upstream_error() {
    let a = contact(1, 1, 0.04);
    let b = contact(2, 1, 0.);
    let mut coarse = path(vec![a]);
    coarse.tolerance_w = 0.002;
    let mut bank = Bank::default();
    let r = coarse.advance(&mut bank, LIMIT).unwrap();
    check(&coarse, &r);
    assert_eq!(r.offers().next().unwrap().method, Method::Euler);
    let mut next = path(vec![b]);
    next.inlet = r.outlet();
    assert!((next.inlet.watts - (-0.04_f64).exp()).abs() > next.tolerance_w);
    let err = next.advance(&mut bank, LIMIT).err().unwrap();
    assert_eq!((err.reason, err.charged), (Stop::OutsideTolerance, 0));
    // Reopen the upstream method in the same solve.
    let joined = path(vec![a, b]);
    let r = joined.advance(&mut bank, LIMIT).unwrap();
    check(&joined, &r);
    assert_eq!(r.offers().next().unwrap().method, Method::Exponential);
    assert!(r.offers().all(|o| !o.cached));
}

#[test]
fn the_inlet_reading_is_verified_before_rounding_its_radius() {
    let mut p = path(vec![contact(1, 4, 0.01)]);
    let r = p.advance(&mut Bank::default(), LIMIT).unwrap();
    assert!(r.verify(&p, LIMIT.total));
    // Both readings lead to the same numerical allowance in the frame.
    p.inlet.radius_w = -0.0;
    assert!(!r.verify(&p, LIMIT.total));
}

#[test]
fn interval_corners_and_revisions() {
    let mut p = path(vec![
        contact(1, 4, 0.01),
        contact(2, 8, 0.02),
        contact(3, 13, 0.005),
    ]);
    p.inlet.radius_w = 1e-4;
    p.stages[0].ntu = [0.0099, 0.0101];
    p.stages[1].ntu = [0.01995, 0.02005];
    p.tolerance_w = 0.0012;
    let mut bank = Bank::default();
    let r = p.advance(&mut bank, LIMIT).unwrap();
    check(&p, &r);
    assert!(r.offers().any(|o| o.method == Method::Exponential));
    assert!(r.offers().any(|o| o.method == Method::Euler));
    let mut stale = p.clone();
    stale.stages.reverse();
    assert!(!r.verify(&stale, LIMIT.total));
    stale = p.clone();
    stale.inlet.radius_w = 0.;
    assert!(!r.verify(&stale, LIMIT.total));
    p.stages[0].revision += 1;
    p.seconds = 0.5;
    assert!(!r.verify(&p, LIMIT.total));
    let revised = p.advance(&mut bank, LIMIT).unwrap();
    check(&p, &revised);
    assert_eq!(revised.heat_j(), 2. * r.heat_j());
    assert_eq!(revised.offers().filter(|o| o.cached).count(), 2);
}

#[test]
fn one_budget_and_no_cache_credit_after_denial() {
    let p = path(vec![contact(1, 4, 0.01), contact(2, 8, 0.02)]);
    let mut bank = Bank::default();
    let too_small = Budget {
        kernels: 9,
        ..LIMIT
    };
    let err = p.advance(&mut bank, too_small).err().unwrap();
    assert_eq!(err.reason, Stop::Budget);
    assert!((1..=LIMIT.total).contains(&err.charged));
    let low = Budget { total: 49, ..LIMIT }; // H=32, fold=8, reserve=10.
    let err = p.advance(&mut bank, low).err().unwrap();
    assert_eq!((err.reason, err.charged), (Stop::Budget, 0));
    let r = p.advance(&mut bank, LIMIT).unwrap();
    check(&p, &r);
    assert!(r.offers().all(|o| !o.cached));
    let cached = p
        .advance(
            &mut bank,
            Budget {
                kernels: 2,
                ..LIMIT
            },
        )
        .unwrap();
    check(&p, &cached);
    assert!(cached.offers().all(|o| o.cached));
    assert_eq!(r.outlet(), cached.outlet());
}

#[test]
fn passive_limits_and_malformed_inputs() {
    let mut p = path((1..=8).map(|id| contact(id, 128, 0.05)).collect());
    let mut bank = Bank::default();
    let r = p.advance(&mut bank, LIMIT).unwrap();
    check(&p, &r);
    assert!(r.outlet().watts > 0. && r.outlet().watts < 1e-20);
    p.inlet.watts = 0.;
    p.tolerance_w = 0.;
    let zero = p.advance(&mut bank, LIMIT).unwrap();
    check(&p, &zero);
    for radius in [-1., f64::NAN, 1.] {
        p.inlet.radius_w = radius;
        assert_eq!(
            p.advance(&mut bank, LIMIT).err().unwrap().reason,
            Stop::InvalidInput
        );
    }
    p.inlet.radius_w = 0.;
    p.stages[1].id = 1;
    assert_eq!(
        p.advance(&mut bank, LIMIT).err().unwrap().reason,
        Stop::InvalidInput
    );
}

#[test]
fn metrics() {
    let mut bank = Bank::default();
    let mut p = path(vec![contact(1, 4, 0.01), contact(2, 8, 0.02)]);
    for (name, tol) in [
        ("coarse", 1.),
        ("mixed", 0.0003),
        ("fine", 1e-8),
        ("reuse", 1e-8),
    ] {
        p.tolerance_w = tol;
        let r = p.advance(&mut bank, LIMIT).unwrap();
        check(&p, &r);
        let kernel: u32 = r.offers().map(|o| o.cost).sum();
        let hits = r.offers().filter(|o| o.cached).count();
        let error = (r.outlet().watts - (-0.2_f64).exp()).abs();
        println!(
            "path={name} out_W={:.12e} heat_J={:.12e} abs_W={error:.12e} bound_W={:.12e} kernel={kernel} charged={} hits={hits}",
            r.outlet().watts,
            r.heat_j(),
            r.outlet().radius_w,
            r.charged()
        );
    }
}

#[test]
fn rounding_at_admission_cannot_seed_a_cache_hit() {
    // Subtracting the fold margin rounds the remaining budget up. Adding
    // it back would exceed the original tolerance by one ulp.
    let mut p = path(vec![contact(1, 1, 0.)]);
    p.inlet.watts = 1.000000000000238;
    p.tolerance_w = 2.0100000000004783e-12;
    let mut bank = Bank::default();
    let err = p.advance(&mut bank, LIMIT).err().unwrap();
    p.tolerance_w = 1e-8;
    let reuse_only = Budget {
        kernels: 1,
        ..LIMIT
    };
    let again = p.advance(&mut bank, reuse_only);
    assert_eq!(again.err().map(|e| e.reason), Some(Stop::Budget));
    assert_eq!(err.reason, Stop::OutsideTolerance);
}
