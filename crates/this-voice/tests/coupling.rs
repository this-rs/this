//! Exercise the public capture and radiation paths together on synthetic gestures.
use this_audio_diagnostics::{auditory::phonation::measure_wav, forward_fft, mono_pcm16_wav};
use this_voice::physiology::{Body, Coupling};
use this_voice::radiation::{Drive, Envelope, Profile, SourceMotion};
use this_voice::{
    CognitivePersona, Error, Geometry, Identity, Intent, PersonaId, Plan, RATE, Span,
};

const COUPLED: Coupling = Coupling {
    airway_m: Some(0.148),
    margin_lag_s: 0.00029,
    motor_variation: 0.008,
};
const OPEN: Geometry = Geometry {
    gap_m: 0.006,
    width_m: 0.04,
    jaw: 0.25,
    rounding: 0.2,
    tip: 0.1,
    blade: 0.2,
    back: 0.,
};

fn shape() -> Envelope {
    Envelope {
        db: std::array::from_fn(|i| -10. * (1. + ((i as f64 - 8.) / 4.).powi(2)).log10()),
        level: -30.,
        onset: [0.; 160],
        offset: [0.; 160],
    }
}

fn plan(phones: &[(&'static str, u32)], whisper: bool, seed: u32) -> Plan<'static> {
    let mut end = 0;
    let spans: Vec<_> = phones
        .iter()
        .map(|&(phone, len)| {
            let first = end;
            end += len;
            Span {
                first,
                end,
                phone,
                stress: false,
            }
        })
        .collect();
    Plan::from_gestures(
        &spans,
        Identity {
            seed,
            pitch_hz: 206.,
            tract_scale: 1.,
        },
        Intent {
            whisper,
            ..Intent::default()
        },
        &CognitivePersona::new(PersonaId(31), "test", "in-memory"),
    )
    .unwrap()
}

fn capture<'a>(p: &'a Plan<'a>, e: &'a Envelope, c: Coupling) -> Result<Drive<'a>, Error> {
    Drive::capture_coupled(0.065, Body::default(), c, None, p, |_| OPEN, |_| Some(e))
}

#[test]
fn zero_coupling_preserves_the_body_trajectory_and_render() {
    let p = plan(
        &[("a", 4700), ("s", 2700), ("m", 2700), ("i", 5400)],
        false,
        31,
    );
    let e = shape();
    let old =
        Drive::capture_body(0.065, Body::default(), None, &p, |_| OPEN, |_| Some(&e)).unwrap();
    let zero = capture(&p, &e, Coupling::default())
        .unwrap()
        .with_glottal_aspiration(0.)
        .unwrap();
    for n in 0..p.samples() as usize {
        let a = old.state(n).unwrap();
        let b = zero.state(n).unwrap();
        assert_eq!(
            (a.pressure_pa, a.flow_m3_s, a.f0_hz),
            (b.pressure_pa, b.flow_m3_s, b.f0_hz)
        );
        assert_eq!(
            old.physiology(n).unwrap().work_j,
            zero.physiology(n).unwrap().work_j
        );
    }
    let profiles = [Profile::default(); 4];
    assert_eq!(
        old.render(&profiles).unwrap(),
        zero.render(&profiles).unwrap()
    );
}

#[test]
fn returned_pressure_and_margin_lag_affect_flow_without_breaking_the_balance() {
    let p = plan(&[("a", 7500), ("sil", RATE / 4), ("u", 5500)], false, 31);
    let e = shape();
    let full = capture(&p, &e, COUPLED).unwrap();
    let no_tube = capture(
        &p,
        &e,
        Coupling {
            airway_m: None,
            ..COUPLED
        },
    )
    .unwrap();
    let no_lag = capture(
        &p,
        &e,
        Coupling {
            margin_lag_s: 0.,
            ..COUPLED
        },
    )
    .unwrap();
    let b = Body::default();
    let mut pressure_difference: f64 = 0.;
    let mut gap_difference: f64 = 0.;
    let (mut air, mut work) = (0., 0.);
    for n in 0..p.samples() as usize {
        let x = full.physiology(n).unwrap();
        let y = full.state(n).unwrap();
        let q = f64::from(y.flow_m3_s);
        assert!(x.transglottal_pa >= 0. && q >= 0. && y.pressure_pa.is_finite());
        pressure_difference = pressure_difference
            .max((x.transglottal_pa - no_tube.physiology(n).unwrap().transglottal_pa).abs());
        gap_difference =
            gap_difference.max((x.glottal_m2 - no_lag.physiology(n).unwrap().glottal_m2).abs());
        // Accumulate the measured flow and loaded pressure, including the rest.
        air += x.inspired_m3_s - q;
        work += q * x.transglottal_pa;
        let volume = b.reserve_m3 * b.initial_fraction + air / f64::from(RATE);
        assert!((x.available_m3 - volume).abs() < 1e-14);
        assert!((x.work_j - work / f64::from(RATE)).abs() < 1e-12);
    }
    assert!(pressure_difference > 1. && gap_difference > 1e-7 && work > 0.);
    let pcm = full
        .with_glottal_aspiration(1.)
        .unwrap()
        .render(&[Profile::default(); 3])
        .unwrap();
    let pause = p.spans()[1];
    assert!(
        pcm[pause.first as usize..pause.end as usize]
            .iter()
            .all(|&x| x == 0)
    );
}

// Measure actual glottal cycles independently of the reported F0. Interpolate
// a descending half-opening crossing to avoid integer-sample jitter.
fn cycles(d: &Drive<'_>) -> Vec<f64> {
    let mut edges = Vec::new();
    let aperture = |n| d.physiology(n).unwrap().glottal_m2;
    let threshold = 6e-6;
    for n in RATE as usize / 5..RATE as usize * 7 / 10 {
        let (a, b) = (aperture(n - 1), aperture(n));
        if a >= threshold && b < threshold {
            edges.push((n - 1) as f64 + (a - threshold) / (a - b));
        }
    }
    edges.windows(2).map(|p| p[1] - p[0]).collect()
}

fn mean(x: &[f64]) -> f64 {
    x.iter().sum::<f64>() / x.len() as f64
}

// Remove the smooth phrase declination from the comparison using first
// differences. A missing or extra cycle would also violate the jump bound.
fn variation(periods: &[f64]) -> (f64, f64) {
    let changes: Vec<_> = periods.windows(2).map(|p| p[1] / p[0] - 1.).collect();
    let drift = mean(&changes);
    let variance = changes.iter().map(|x| (x - drift).powi(2)).sum::<f64>() / changes.len() as f64;
    let jump = changes.into_iter().map(f64::abs).fold(0., f64::max);
    (variance.sqrt(), jump)
}

#[test]
fn seeded_motor_variation_perturbs_cycles_but_preserves_register_and_continuity() {
    let p = plan(&[("a", RATE)], false, 31);
    let e = shape();
    let fixed = capture(
        &p,
        &e,
        Coupling {
            motor_variation: 0.,
            ..COUPLED
        },
    )
    .unwrap();
    let varied = capture(&p, &e, COUPLED).unwrap();
    let (a, b) = (cycles(&fixed), cycles(&varied));
    assert!(a.len() > 80 && a.len().abs_diff(b.len()) <= 2);
    assert!((mean(&b) / mean(&a) - 1.).abs() < 0.01);
    let (spread, jump) = variation(&b);
    assert!(spread > variation(&a).0 * 2. && spread > 0.001 && jump < 0.03);
    assert_eq!(b, cycles(&capture(&p, &e, COUPLED).unwrap()));
    let other = plan(&[("a", RATE)], false, 53);
    assert_ne!(b, cycles(&capture(&other, &e, COUPLED).unwrap()));

    // The acoustic check uses only quantized waveforms, without access to
    // either glottal trace or its crossings.
    let heard = |d: Drive<'_>| {
        let pcm = d
            .with_glottal_aspiration(1.)
            .unwrap()
            .render(&[Profile::default()])
            .unwrap();
        let wav = mono_pcm16_wav(RATE, &pcm).unwrap();
        let track = measure_wav(&wav).unwrap();
        track
            .frames()
            .iter()
            .filter(|f| f.first >= RATE / 5 && f.end <= RATE * 7 / 10)
            .map(|f| f64::from(RATE) / f.f0_hz.expect("sustained voicing"))
            .collect::<Vec<_>>()
    };
    let (x, y) = (heard(fixed), heard(varied));
    assert!(x.len() > 40 && x.len() == y.len());
    assert!((mean(&x) / mean(&y) - 1.).abs() < 0.01);
    assert!(variation(&y).0 > variation(&x).0);
}

#[test]
fn glottal_aspiration_spares_whispers_and_both_kinds_of_jet() {
    let e = shape();
    for (phone, whisper, changes) in [
        ("a", false, true),
        ("a", true, false),
        ("s", false, false),
        ("z", false, false),
    ] {
        let p = plan(&[(phone, RATE / 6)], whisper, 31);
        let source = |c| {
            capture(&p, &e, c)
                .unwrap()
                .with_tract_phase()
                .with_radiated_aspiration()
        };
        let d = source(COUPLED);
        let profile = [Profile::default()];
        let dry = d.render(&profile).unwrap();
        assert!(dry.iter().any(|&v| v != 0));
        if whisper || phone == "s" {
            let fixed = source(Coupling {
                motor_variation: 0.,
                ..COUPLED
            });
            assert_eq!(dry, fixed.render(&profile).unwrap());
            assert!((0..p.samples() as usize).all(|n| d.state(n).unwrap().f0_hz == 0.));
        }
        let modulated = d
            .with_glottal_aspiration(1.)
            .unwrap()
            .render(&profile)
            .unwrap();
        assert_eq!(dry != modulated, changes, "{phone} whisper={whisper}");
    }
}

#[test]
fn invalid_coupling_and_unbound_aspiration_fail() {
    let p = plan(&[("a", 1200)], false, 31);
    let e = shape();
    for (airway_m, margin_lag_s, motor_variation) in [
        (Some(f64::NAN), 0., 0.),
        (Some(0.089), 0., 0.),
        (Some(0.221), 0., 0.),
        (None, -0.0001, 0.),
        (None, 0.00081, 0.),
        (None, f64::NAN, 0.),
        (None, 0., f64::INFINITY),
        (None, 0., -0.001),
        (None, 0., 0.021),
    ] {
        let c = Coupling {
            airway_m,
            margin_lag_s,
            motor_variation,
        };
        assert!(matches!(capture(&p, &e, c), Err(Error::Control)));
    }
    for amount in [-0.01, 1.01, f64::NAN] {
        assert!(matches!(
            capture(&p, &e, COUPLED)
                .unwrap()
                .with_glottal_aspiration(amount),
            Err(Error::Control)
        ));
    }
    let no_body = Drive::capture_inertial(0., &p, |_| OPEN, |_| Some(&e)).unwrap();
    assert!(matches!(
        no_body.with_glottal_aspiration(1.),
        Err(Error::Control)
    ));
}

#[test]
fn finite_eddy_length_reduces_rapid_noise_without_retiming_or_damping_jets() {
    let e = shape();
    for (phone, whisper) in [
        ("a", false),
        ("a", true),
        ("s", false),
        ("z", false),
        ("ʃ", false),
        ("ʒ", false),
        ("t", false),
    ] {
        let p = plan(&[(phone, RATE / 3)], whisper, 31);
        let source = || {
            capture(&p, &e, COUPLED)
                .unwrap()
                .with_glottal_aspiration(1.)
                .unwrap()
                .with_tract_phase()
        };
        let k = [Profile::default()];
        let dry = source().render(&k).unwrap();
        let render = |l| {
            source()
                .with_aspiration_length(l)
                .unwrap()
                .render(&k)
                .unwrap()
        };
        assert_eq!(dry, render(0.));
        let wet = render(0.00115);
        assert_eq!(wet.len(), dry.len());
        if phone == "a" && !whisper {
            // Sum of squared second differences weights HF by 16 sin⁴(ω/2).
            let rapid = |x: &[i16]| {
                x.windows(3)
                    .map(|w| (f64::from(w[0]) - 2. * f64::from(w[1]) + f64::from(w[2])).powi(2))
                    .sum::<f64>()
            };
            assert!(rapid(&wet) < rapid(&dry));
            assert_ne!(wet, render(0.00190));
            for l in [f64::NAN, f64::INFINITY, -0.001, 0.0041] {
                assert!(matches!(
                    source().with_aspiration_length(l),
                    Err(Error::Control)
                ));
            }
        } else {
            assert_eq!(dry, wet, "{phone} whisper={whisper}");
        }
    }
}

fn moving<'a>(p: &'a Plan<'a>, e: &'a Envelope, m: SourceMotion) -> Result<Drive<'a>, Error> {
    Drive::capture_moving(0.065, Body::default(), m, None, p, |_| OPEN, |_| Some(e))
}

#[test]
fn zero_motion_preserves_coupling_and_invalid_controls_are_rejected() {
    let p = plan(&[("a", 4800), ("s", 3600), ("i", 4200)], false, 31);
    let e = shape();
    let old = capture(&p, &e, COUPLED).unwrap();
    let zero = SourceMotion {
        coupling: COUPLED,
        relaxation_s: Some(0.012),
        ..SourceMotion::default()
    };
    let d = moving(&p, &e, zero).unwrap();
    let profiles = [Profile::default(); 3];
    assert_eq!(old.render(&profiles).unwrap(), d.render(&profiles).unwrap());
    for n in 0..p.samples() as usize {
        let a = old.physiology(n).unwrap();
        let b = d.physiology(n).unwrap();
        assert_eq!(
            (a.glottal_m2, a.available_m3, a.work_j),
            (b.glottal_m2, b.available_m3, b.work_j)
        );
    }
    for bad in [-0.001, 1.001, f64::NAN, f64::INFINITY] {
        for m in [
            SourceMotion { jet: bad, ..zero },
            SourceMotion { fold: bad, ..zero },
        ] {
            assert!(matches!(moving(&p, &e, m), Err(Error::Control)));
        }
    }
    for bad in [0.00099, 0.01201, f64::NAN, f64::INFINITY] {
        let m = SourceMotion {
            relaxation_s: Some(bad),
            ..zero
        };
        assert!(matches!(moving(&p, &e, m), Err(Error::Control)));
    }
    let mut invalid = zero;
    invalid.coupling.motor_variation = f64::NAN;
    assert!(matches!(moving(&p, &e, invalid), Err(Error::Control)));
}

// Centre of power above 3 kHz in a 23 ms window, independent of overall gain.
fn jet_centre(pcm: &[i16], start: usize) -> f64 {
    let mut re: [f64; 1024] = std::array::from_fn(|i| {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / 1023.).cos();
        w * f64::from(pcm[start + i])
    });
    let mut im = [0.; 1024];
    forward_fft(&mut re, &mut im).unwrap();
    let mut power = 0.;
    let mut moment = 0.;
    for i in 1..=512 {
        let hz = i as f64 * f64::from(RATE) / 1024.;
        if hz >= 3000. {
            let weight = if i == 512 { 1. } else { 2. };
            let p = weight * (re[i].powi(2) + im[i].powi(2));
            power += p;
            moment += p * hz;
        }
    }
    assert!(power > 0.);
    moment / power
}

#[test]
fn moving_jet_shifts_sibilant_power_and_spares_other_classes() {
    // A stationary, localized noise band makes a moving resonance observable.
    let e = Envelope {
        db: std::array::from_fn(|i| -20. * (1. + ((i as f64 - 92.) / 5.).powi(2)).log10()),
        ..shape()
    };
    let jet = SourceMotion {
        jet: 1.,
        ..COUPLED.into()
    };
    for phone in ["s", "z", "ʃ", "ʒ", "f", "v", "t", "a"] {
        let p = plan(&[(phone, RATE / 7)], false, 31);
        let dry = capture(&p, &e, COUPLED).unwrap();
        let wet = moving(&p, &e, jet).unwrap();
        let profiles = [Profile::default()];
        let a = dry.render(&profiles).unwrap();
        let b = wet.render(&profiles).unwrap();
        assert!(a.iter().any(|&v| v != 0));
        if !matches!(phone, "s" | "z" | "ʃ" | "ʒ") {
            assert_eq!(a, b, "{phone}");
            continue;
        }
        let shift = |n| jet_centre(&b, n) - jet_centre(&a, n);
        assert!(
            shift(3200) - shift(0) > 300.,
            "{phone} {} {}",
            shift(0),
            shift(3200)
        );
        // The downstream noise shape must not feed back into the breath.
        for n in 0..p.samples() as usize {
            assert_eq!(
                dry.state(n).unwrap().flow_m3_s,
                wet.state(n).unwrap().flow_m3_s
            );
        }
    }
}

#[test]
fn fold_motion_changes_area_flow_and_radiated_level_over_successive_cycles() {
    let p = plan(&[("a", RATE)], false, 31);
    let e = shape();
    // Keep pitch independent of pressure so both recordings share one clock.
    let fixed = SourceMotion {
        coupling: Coupling {
            motor_variation: 0.,
            ..COUPLED
        },
        ..SourceMotion::default()
    };
    let flex = SourceMotion { fold: 1., ..fixed };
    let source = |m| {
        Drive::capture_moving(0., Body::default(), m, None, &p, |_| OPEN, |_| Some(&e)).unwrap()
    };
    let dry = source(fixed);
    let wet = source(flex);
    let response_time = |seconds| {
        source(SourceMotion {
            relaxation_s: Some(seconds),
            ..flex
        })
    };
    let fast = response_time(0.001);
    let slow = response_time(0.012);
    let render = |d: &Drive<'_>| d.render(&[Profile::default()]).unwrap();
    let a = render(&dry);
    let b = render(&wet);
    assert_eq!(b, render(&source(flex)));
    // Locate the rising edge from the control aperture. Include the peak
    // opening, the closing pulse and the low-flow phase in each interval.
    let edges: Vec<_> = (RATE as usize / 5..RATE as usize * 7 / 10)
        .filter(|&n| {
            dry.physiology(n - 1).unwrap().glottal_m2 < 6e-6
                && dry.physiology(n).unwrap().glottal_m2 >= 6e-6
        })
        .collect();
    assert!(edges.len() > 80);
    let mut area = Vec::new();
    let mut fast_area = Vec::new();
    let mut slow_area = Vec::new();
    let mut flow = Vec::new();
    let mut level = Vec::new();
    for w in edges.windows(2) {
        let span = w[0]..w[1];
        let peak = |d: &Drive<'_>| {
            span.clone()
                .map(|n| d.physiology(n).unwrap().glottal_m2)
                .fold(0., f64::max)
        };
        let volume = |d: &Drive<'_>| {
            span.clone()
                .map(|n| f64::from(d.state(n).unwrap().flow_m3_s))
                .sum::<f64>()
        };
        let energy = |pcm: &[i16]| {
            pcm[span.clone()]
                .iter()
                .map(|&v| f64::from(v).powi(2))
                .sum::<f64>()
        };
        let control = peak(&dry);
        area.push(peak(&wet) / control);
        fast_area.push(peak(&fast) / control);
        slow_area.push(peak(&slow) / control);
        flow.push(volume(&wet) / volume(&dry));
        level.push((energy(&b) / energy(&a)).sqrt());
        assert_eq!(
            dry.state(w[0]).unwrap().f0_hz,
            wet.state(w[0]).unwrap().f0_hz
        );
    }
    // Regress cycle-to-cycle changes in volume and PCM amplitude on the
    // changes in peak area. Common gains and slow trends divide out.
    let response = |y: &[f64]| {
        let mut xy = 0.;
        let mut xx = 0.;
        for (u, v) in area.windows(2).zip(y.windows(2)) {
            let dx = u[1] - u[0];
            xx += dx * dx;
            xy += dx * (v[1] - v[0]);
        }
        xy / xx
    };
    let spread = variation(&area).0;
    assert!(spread > 0.01);
    assert!(variation(&slow_area).0 < spread && spread < variation(&fast_area).0);
    assert!(response(&flow) > 0.4);
    assert!(response(&level) > 0.65);
}

#[test]
fn transverse_motion_preserves_whispered_and_unvoiced_sources() {
    let e = shape();
    for (phone, whisper) in [("a", true), ("s", true), ("s", false)] {
        let p = plan(&[(phone, RATE / 8)], whisper, 31);
        let jet = SourceMotion {
            jet: 1.,
            ..COUPLED.into()
        };
        let dry = moving(&p, &e, jet).unwrap();
        let wet = moving(&p, &e, SourceMotion { fold: 1., ..jet }).unwrap();
        let profiles = [Profile::default()];
        let a = dry.render(&profiles).unwrap();
        assert!(a.iter().any(|&v| v != 0));
        assert_eq!(a, wet.render(&profiles).unwrap());
        for n in 0..p.samples() as usize {
            assert_eq!(wet.physiology(n).unwrap().oscillation, 0.);
            assert_eq!(wet.state(n).unwrap().f0_hz, 0.);
            assert_eq!(
                dry.physiology(n).unwrap().glottal_m2,
                wet.physiology(n).unwrap().glottal_m2
            );
        }
    }
}
