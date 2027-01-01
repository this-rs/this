use this_physics::relativity::{Causal, Separation};

#[test]
fn endpoints_are_admitted_but_boosted_coordinates_must_stay_in_range() {
    let s = Separation { ct: 1e12, x: -5e11 };
    assert_eq!(s.boost(0.), Some(s));
    assert_eq!(s.boost(0.99), None);
    assert_eq!(
        Separation {
            ct: 1e12_f64.next_up(),
            ..s
        }
        .boost(0.),
        None
    );
}

#[test]
fn rounding_must_not_turn_a_strict_interval_into_a_light_ray() {
    let short = 5_f64.next_down();
    for (ct, x, class) in [
        (5., short, Causal::Timelike),
        (short, 5., Causal::Spacelike),
    ] {
        let s = Separation { ct, x };
        assert_eq!(s.causal(), Some(class));
        assert_eq!(s.boost(-0.99), None);
    }
    let ray = Separation { ct: 5., x: 5. };
    assert_eq!(ray.boost(-0.99).unwrap().causal(), Some(Causal::Lightlike));
}

#[test]
fn consecutive_boosts_match_velocity_addition() {
    let s = Separation { ct: 5., x: 3. };
    let (a, b) = (0.6, -0.4);
    let chained = s.boost(a).unwrap().boost(b).unwrap();
    let direct = s.boost((a + b) / (1. + a * b)).unwrap();
    assert_eq!(chained.causal(), Some(Causal::Timelike));
    assert!((chained.ct - direct.ct).abs() < 1e-13);
    assert!((chained.x - direct.x).abs() < 1e-13);
}
