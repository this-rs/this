//! Mechanical identities and separate observations on the radiated PCM.
use this_audio_diagnostics::{auditory::phonation::measure_wav, mono_pcm16_wav};
use this_voice::physiology::Body;
use this_voice::radiation::{Drive, Envelope, Profile};
use this_voice::{
    CognitivePersona, Error, Geometry, Identity, Intent, PersonaId, Plan, RATE, Span,
};

const ID: Identity = Identity {
    pitch_hz: 184.,
    tract_scale: 1.,
    seed: 31,
};
const OPEN: Geometry = Geometry {
    gap_m: 0.005,
    width_m: 0.038,
    jaw: 0.25,
    rounding: 0.2,
    tip: 0.4,
    blade: 0.5,
    back: 0.,
};
fn envelope() -> Envelope {
    Envelope {
        db: std::array::from_fn(|i| -12. * (1. + ((i as f64 - 8.) / 3.).powi(2)).log10()),
        level: -30.,
        onset: [0.; 160],
        offset: [0.; 160],
    }
}
fn persona() -> CognitivePersona {
    CognitivePersona::new(PersonaId(31), "test", "in-memory")
}
fn plan(phones: &[(&'static str, u32)], intent: Intent) -> Plan<'static> {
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
    Plan::from_gestures(&spans, ID, intent, &persona()).unwrap()
}

#[test]
fn air_and_pressure_work_balance_on_the_output_clock() {
    let p = plan(
        &[
            ("a", 4800),
            ("p", 3700),
            ("ɛ̃", 5100),
            ("sil", 16000),
            ("s", 4400),
            ("i", 5000),
        ],
        Intent {
            rate_milli: 1317,
            ..Intent::default()
        },
    );
    let b = Body::default();
    let e = envelope();
    let mut calls = 0;
    let d = Drive::capture_body(
        0.13,
        b,
        None,
        &p,
        |n| {
            assert_eq!(n, calls);
            calls += 1;
            OPEN
        },
        |_| Some(&e),
    )
    .unwrap();
    assert_eq!(calls, p.samples());
    assert!(d.physiology(calls as usize).is_none());
    let pcm = d.render(&[Profile::default(); 6]).unwrap();
    assert_eq!(pcm.len(), p.samples() as usize);
    let (mut incoming, mut outgoing, mut power_sum) = (0., 0., 0.);
    for span in p.spans() {
        for (n, &received) in pcm
            .iter()
            .enumerate()
            .take(span.end as usize)
            .skip(span.first as usize)
        {
            let s = d.state(n).unwrap();
            let x = d.physiology(n).unwrap();
            let q = f64::from(s.flow_m3_s);
            assert!((0. ..=b.reserve_m3).contains(&x.available_m3));
            assert!((0. ..=f64::from(s.pressure_pa)).contains(&x.transglottal_pa));
            assert!((0. ..=1.).contains(&x.oscillation));
            assert!(q >= 0. && x.inspired_m3_s >= 0.);
            assert!((x.glottal_m2 * (2. * x.transglottal_pa / 1.2).sqrt() - q).abs() < 1e-12);
            if span.phone == "sil" {
                assert_eq!((received, q, s.f0_hz, x.oscillation), (0, 0., 0., 0.));
            } else {
                assert_eq!(x.inspired_m3_s, 0.);
            }
            if s.f0_hz > 0. {
                let hz = (x.tension_n / b.linear_mass_kg_m).sqrt() / (2. * b.fold_length_m);
                assert!((hz - f64::from(s.f0_hz)).abs() < 1e-8);
            }
            // Integrate the reported rates separately and convert to SI totals once.
            incoming += x.inspired_m3_s;
            outgoing += q;
            power_sum += x.transglottal_pa * q;
            let volume =
                b.reserve_m3 * b.initial_fraction + (incoming - outgoing) / f64::from(RATE);
            assert!((x.available_m3 - volume).abs() < 1e-14);
            assert!((x.work_j - power_sum / f64::from(RATE)).abs() < 1e-12);
        }
    }
    assert!(incoming > 0. && outgoing > 0. && power_sum > 0.);
}

#[test]
fn inspiration_needs_a_quarter_second_after_retiming() {
    let e = envelope();
    for (length, rate_milli, refills) in [
        (RATE / 4 - 1, 1000, false),
        (RATE / 4, 1000, true),
        (RATE / 4, 1250, false),
        (RATE / 5, 800, true),
    ] {
        let p = plan(
            &[("a", 4100), ("sil", length), ("a", 4100)],
            Intent {
                rate_milli,
                ..Intent::default()
            },
        );
        let d = Drive::capture_body(0., Body::default(), None, &p, |_| OPEN, |_| Some(&e)).unwrap();
        let rest = p.spans()[1];
        let state = |n: u32| d.physiology(n as usize).unwrap();
        let before = state(rest.first - 1);
        for n in rest.first..rest.end {
            let x = state(n);
            assert_eq!(x.inspired_m3_s > 0., refills);
            assert_eq!(x.work_j, before.work_j);
            assert_eq!(x.available_m3 > state(n - 1).available_m3, refills);
        }
        assert_eq!(state(rest.end).inspired_m3_s, 0.);
    }
}

#[test]
fn low_reserve_stops_voicing_and_an_empty_source_cannot_radiate() {
    let p = plan(&[("a", RATE)], Intent::default());
    let e = envelope();
    let make = |initial_fraction| {
        Drive::capture_body(
            0.,
            Body {
                reserve_m3: 0.0003,
                initial_fraction,
                ..Body::default()
            },
            None,
            &p,
            |_| OPEN,
            |_| Some(&e),
        )
        .unwrap()
    };
    let low = make(0.16);
    let full = make(1.);
    let empty = make(0.);
    let last = p.samples() as usize - 1;
    assert!(low.state(1800).unwrap().f0_hz > 0.);
    assert!(low.physiology(1800).unwrap().transglottal_pa > Body::default().threshold_pa);
    assert!(low.physiology(last).unwrap().transglottal_pa < Body::default().threshold_pa);
    assert_eq!(
        low.state(last).unwrap().f0_hz,
        0.,
        "{:?}",
        low.physiology(last)
    );
    assert!(full.state(last).unwrap().f0_hz > 0.);
    let spent = |d: &Drive<'_>| d.physiology(last).unwrap().work_j;
    assert!(spent(&full) > spent(&low) && spent(&low) > 0.);
    assert_eq!(spent(&empty), 0.);
    assert!(
        empty
            .render(&[Profile::default()])
            .unwrap()
            .iter()
            .all(|&x| x == 0)
    );
}

#[test]
fn onset_depends_on_pressure_difference_even_with_air_and_a_voiced_target() {
    let p = plan(&[("a", RATE / 6)], Intent::default());
    let e = envelope();
    let narrow = Geometry {
        gap_m: 0.0007,
        ..OPEN
    };
    let make = |threshold_pa| {
        Drive::capture_body(
            0.,
            Body {
                threshold_pa,
                ..Body::default()
            },
            None,
            &p,
            |_| narrow,
            |_| Some(&e),
        )
        .unwrap()
    };
    let high = make(550.);
    let n = p.samples() as usize - 1;
    let s = high.state(n).unwrap();
    assert!(s.pressure_pa > 550. && s.flow_m3_s > 0.);
    assert!(high.physiology(n).unwrap().transglottal_pa < 550.);
    assert!((0..=n).all(|i| high.state(i).unwrap().f0_hz == 0.));
    assert!(make(185.).state(n).unwrap().f0_hz > 0.);
}

#[test]
fn changing_fold_mass_leaves_a_whisper_unvoiced_with_nonzero_pcm() {
    let p = plan(
        &[("a", RATE / 6)],
        Intent {
            whisper: true,
            ..Intent::default()
        },
    );
    let e = envelope();
    let render = |linear_mass_kg_m| {
        let b = Body {
            linear_mass_kg_m,
            ..Body::default()
        };
        let d = Drive::capture_body(0.13, b, None, &p, |_| OPEN, |_| Some(&e)).unwrap();
        for n in 0..p.samples() as usize {
            assert_eq!(d.state(n).unwrap().f0_hz, 0.);
            assert_eq!(d.physiology(n).unwrap().oscillation, 0.);
        }
        assert!(d.physiology(p.samples() as usize - 1).unwrap().work_j > 0.);
        d.render(&[Profile::default()]).unwrap()
    };
    let a = render(0.008);
    assert!(a.iter().any(|&v| v != 0));
    assert_eq!(a, render(0.0125));
}

#[test]
fn independently_estimated_pcm_pitch_follows_length_and_mass() {
    let p = plan(&[("a", RATE / 2)], Intent::default());
    let e = envelope();
    let observe = |b| {
        let d = Drive::capture_body(0., b, None, &p, |_| OPEN, |_| Some(&e)).unwrap();
        let pcm = d.render(&[Profile::default()]).unwrap();
        // The receiver sees only the waveform, never the source trace or plan.
        let track = measure_wav(&mono_pcm16_wav(RATE, &pcm).unwrap()).unwrap();
        let mut pitches: Vec<_> = track
            .frames()
            .iter()
            .filter(|f| f.first >= RATE / 10 && f.end <= RATE / 4)
            .filter_map(|f| f.f0_hz)
            .collect();
        assert!(pitches.len() >= 8);
        pitches.sort_by(f64::total_cmp);
        pitches[pitches.len() / 2]
    };
    let base = Body::default();
    let hz = observe(base);
    // Both interventions predict a ratio of 0.8 under the same tension command.
    for b in [
        Body {
            fold_length_m: 1.25 * base.fold_length_m,
            ..base
        },
        Body {
            linear_mass_kg_m: 1.25_f64.powi(2) * base.linear_mass_kg_m,
            ..base
        },
    ] {
        let ratio = observe(b) / hz;
        assert!((ratio - 0.8).abs() < 0.035, "observed pitch ratio {ratio}");
    }
}

#[test]
fn body_capture_is_opt_in_and_refuses_a_second_excitation_or_invalid_body() {
    let p = plan(&[("a", 4100)], Intent::default());
    let e = envelope();
    let prior = Drive::capture_inertial(0., &p, |_| OPEN, |_| Some(&e)).unwrap();
    assert!(prior.physiology(0).is_none());
    let pcm = [1; 4100];
    let incident = Plan::solve(&pcm, p.spans(), ID, Intent::default(), &persona()).unwrap();
    let base = Body::default();
    for (source, body) in [
        (&incident, base),
        (
            &p,
            Body {
                reserve_m3: 0.,
                ..base
            },
        ),
        (
            &p,
            Body {
                initial_fraction: f64::NAN,
                ..base
            },
        ),
        (
            &p,
            Body {
                threshold_pa: f64::INFINITY,
                ..base
            },
        ),
        (
            &p,
            Body {
                linear_mass_kg_m: 0.,
                ..base
            },
        ),
        (
            &p,
            Body {
                fold_length_m: 0.009,
                linear_mass_kg_m: 0.004,
                ..base
            },
        ),
    ] {
        assert!(matches!(
            Drive::capture_body(0., body, None, source, |_| OPEN, |_| Some(&e)),
            Err(Error::Control)
        ));
    }
}
