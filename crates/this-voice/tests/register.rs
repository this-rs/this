//! Separate register commands from downstream radiation on the same sample clock.
use this_audio_diagnostics::{auditory::phonation::measure_wav, mono_pcm16_wav};
use this_voice::physiology::{Body, Coupling};
use this_voice::radiation::{Drive, Envelope, Profile, Register, SourceMotion};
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

const MOTION: SourceMotion = SourceMotion {
    coupling: COUPLED,
    jet: 1.,
    fold: 0.6,
    relaxation_s: None,
};
fn base() -> Register {
    Register {
        motion: MOTION,
        ..Register::default()
    }
}

// Two groups with an internal pause and a final rest. A terminal question
// should leave the first group alone, including its initial stressed vowel.
fn plan(question: bool, whisper: bool) -> Plan<'static> {
    let mut end = 0;
    let spans = [
        ("a", 5600),
        ("s", 4400),
        ("i", 6500),
        ("sil", 4800),
        ("m", 3000),
        ("u", 15300),
        ("sil", 1800),
    ]
    .map(|(phone, len)| {
        let first = end;
        end += len;
        Span {
            first,
            end,
            phone,
            stress: matches!(phone, "a" | "u"),
        }
    });
    Plan::from_gestures(
        &spans,
        Identity {
            seed: 31,
            pitch_hz: 206.,
            tract_scale: 1.,
        },
        Intent {
            question,
            whisper,
            ..Intent::default()
        },
        &CognitivePersona::new(PersonaId(31), "test", "in-memory"),
    )
    .unwrap()
}

fn capture<'a>(p: &'a Plan<'a>, e: &'a Envelope, r: Register) -> Result<Drive<'a>, Error> {
    Drive::capture_register(0.065, Body::default(), r, None, p, |_| OPEN, |_| Some(e))
}

fn render(p: &Plan<'_>, d: Drive<'_>, air: f64) -> Vec<i16> {
    let y = d
        .with_connected_voicing()
        .with_tract_phase()
        .with_glottal_aspiration(air)
        .unwrap()
        .render(&vec![Profile::default(); p.spans().len()])
        .unwrap();
    assert_eq!(y.len(), p.samples() as usize);
    assert!(y.iter().any(|&v| v != 0));
    for s in p.spans().iter().filter(|s| s.phone == "sil") {
        assert!(y[s.first as usize..s.end as usize].iter().all(|&v| v == 0));
    }
    y
}

fn same_source(a: &Drive<'_>, b: &Drive<'_>, samples: u32) {
    for n in 0..samples as usize {
        let state = |d: &Drive<'_>| {
            let x = d.state(n).unwrap();
            let y = d.physiology(n).unwrap();
            (
                [x.pressure_pa, x.flow_m3_s, x.f0_hz, x.velum, x.aperture_m2],
                [
                    y.available_m3,
                    y.inspired_m3_s,
                    y.transglottal_pa,
                    y.glottal_m2,
                    y.oscillation,
                    y.tension_n,
                    y.work_j,
                ],
            )
        };
        assert_eq!(state(a), state(b), "sample {n}");
    }
}

#[test]
fn neutral_register_preserves_the_moving_source_and_pcm() {
    let p = plan(false, false);
    let e = shape();
    let old = Drive::capture_moving(
        0.065,
        Body::default(),
        MOTION,
        None,
        &p,
        |_| OPEN,
        |_| Some(&e),
    )
    .unwrap();
    let new = capture(&p, &e, base()).unwrap();
    same_source(&old, &new, p.samples());
    assert_eq!(render(&p, old, 1.), render(&p, new, 1.));
}

#[test]
fn register_rejects_bad_amounts_and_invalid_nested_motion() {
    let p = plan(false, false);
    let e = shape();
    for x in [-0.001, 1.001, f64::NAN, f64::INFINITY] {
        for r in [
            Register {
                inflection: x,
                ..base()
            },
            Register {
                support: x,
                ..base()
            },
            Register {
                radiation: x,
                ..base()
            },
            Register {
                compliance: x,
                ..base()
            },
            Register {
                motion: SourceMotion { fold: x, ..MOTION },
                ..base()
            },
        ] {
            assert!(matches!(capture(&p, &e, r), Err(Error::Control)));
        }
    }
}

#[test]
fn support_and_aspiration_radiation_change_sound_without_changing_the_body() {
    let p = plan(false, false);
    let e = shape();
    let control = Register {
        inflection: 1.,
        ..base()
    };
    let support = Register {
        support: 1.,
        ..control
    };
    let radiation = Register {
        radiation: 1.,
        ..control
    };
    let source = |r| capture(&p, &e, r).unwrap();
    let (a, b, c) = (source(control), source(support), source(radiation));
    same_source(&a, &b, p.samples());
    same_source(&a, &c, p.samples());
    let last = p.spans()[5];
    let end = last.end as usize;
    let release = |pcm: &[i16]| {
        pcm[end - 2400..end]
            .iter()
            .map(|&x| f64::from(x).powi(2))
            .sum::<f64>()
    };
    let high = |pcm: &[i16]| {
        pcm[last.first as usize..end]
            .windows(3)
            .map(|w| (f64::from(w[0]) - 2. * f64::from(w[1]) + f64::from(w[2])).powi(2))
            .sum::<f64>()
    };
    let dry = render(&p, a, 1.);
    assert!(release(&render(&p, b, 1.)) > release(&dry));
    assert!(high(&render(&p, c, 1.)) > high(&dry));
    // With no modulated aspiration there is no such path to radiate.
    assert_eq!(
        render(&p, source(control), 0.),
        render(&p, source(radiation), 0.)
    );
}

#[test]
fn inflection_reaches_the_folds_and_only_the_final_group_marks_the_question() {
    let statement = plan(false, false);
    let question = plan(true, false);
    let e = shape();
    let directed = Register {
        inflection: 1.,
        ..base()
    };
    let a = capture(&statement, &e, directed).unwrap();
    let b = capture(&question, &e, directed).unwrap();
    let fixed = capture(&statement, &e, base()).unwrap();
    let first = statement.spans()[0];
    assert!((first.first..first.end).any(|n| {
        let tension = |d: &Drive<'_>| d.physiology(n as usize).unwrap().tension_n;
        (tension(&a) - tension(&fixed)).abs() > 1e-6
    }));
    same_source(&a, &b, statement.spans()[3].end);
    // Compare the middle and end of the last vowel from the emitted PCM,
    // independently of command, closure events or reported pitch.
    let landing = |p: &Plan<'_>, d: Drive<'_>| {
        let pcm = render(p, d, 0.);
        let wav = mono_pcm16_wav(RATE, &pcm).unwrap();
        let track = measure_wav(&wav).unwrap();
        let end = p.spans()[5].end;
        // A 40 ms frame can lose periodicity on a steep descent. Use
        // disjoint intervals wide enough for several supported estimates.
        let width = RATE / 7;
        let mean = |offset: u32| {
            let x: Vec<_> = track
                .frames()
                .iter()
                .filter(|f| f.first >= end - offset - width && f.end <= end - offset)
                .filter_map(|f| f.f0_hz)
                .collect();
            assert!(x.len() >= 3);
            x.iter().sum::<f64>() / x.len() as f64
        };
        mean(0) - mean(width)
    };
    assert!(landing(&statement, a) < 0.);
    assert!(landing(&question, b) > 0.);
}

#[test]
fn whispered_register_preserves_unvoiced_flow_and_sound() {
    let p = plan(true, true);
    let e = shape();
    let a = capture(&p, &e, base()).unwrap();
    let b = capture(
        &p,
        &e,
        Register {
            inflection: 1.,
            support: 1.,
            radiation: 1.,
            compliance: 1.,
            ..base()
        },
    )
    .unwrap();
    same_source(&a, &b, p.samples());
    for n in 0..p.samples() as usize {
        assert_eq!(b.state(n).unwrap().f0_hz, 0.);
        assert_eq!(b.physiology(n).unwrap().oscillation, 0.);
    }
    assert_eq!(render(&p, a, 1.), render(&p, b, 1.));
}

#[test]
fn compliant_return_changes_flow_but_preserves_the_clock_and_silences() {
    let p = plan(false, false);
    let e = shape();
    let a = capture(&p, &e, base()).unwrap();
    let b = capture(
        &p,
        &e,
        Register {
            compliance: 1.,
            ..base()
        },
    )
    .unwrap();
    let mut diff = 0;
    for n in 0..p.samples() as usize {
        if a.state(n).unwrap().flow_m3_s != b.state(n).unwrap().flow_m3_s {
            diff += 1;
        }
    }
    assert!(diff > 2000);
    let aa = render(&p, a, 1.);
    let bb = render(&p, b, 1.);
    assert_eq!(aa.len(), bb.len());
    assert_ne!(aa, bb);
    for s in p.spans().iter().filter(|s| s.phone == "sil") {
        assert!(bb[s.first as usize..s.end as usize].iter().all(|&v| v == 0));
    }
}

fn modal() -> Register {
    let mut r = base();
    r.motion.coupling.margin_lag_s = 0.;
    r.motion.coupling.motor_variation = 0.;
    r
}

#[test]
fn observed_pitch_needs_air_and_two_descending_crossings() {
    use this_voice::vibration::Tissue;
    let e = shape();
    for (whisper, fraction) in [(false, 0.0), (true, 0.8), (false, 0.8)] {
        let p = plan(false, whisper);
        let b = Body {
            initial_fraction: fraction,
            ..Body::default()
        };
        let open = |r| {
            Drive::capture_self_excited(
                0.,
                (b, Tissue::default()),
                r,
                None,
                &p,
                |_| OPEN,
                |_| Some(&e),
            )
        };
        assert!(matches!(open(base()), Err(Error::Control)));
        let d = open(modal()).unwrap();
        let mut last = None;
        let mut cycles = 0;
        for n in 0..p.samples() as usize {
            let f = d.vibration(n).unwrap();
            let hz = d.state(n).unwrap().f0_hz;
            assert_eq!(hz, f.period.map_or(0., |t| (f64::from(RATE) / t) as f32));
            assert!(f.lower_m.is_finite() && f.upper_m.is_finite());
            if f.period.is_none() {
                last = None;
            }
            if let Some(part) = f.crossing {
                let t = n as f64 + part;
                assert!((0.0..=1.0).contains(&part) && f.velocity_m_s < 0.);
                if let Some(prev) = last {
                    let dt: f64 = t - prev;
                    assert!((dt - f.period.unwrap()).abs() < 1e-8);
                }
                last = Some(t);
                cycles += 1;
            }
        }
        if whisper || fraction == 0. {
            assert_eq!(cycles, 0);
        } else {
            assert!(cycles > 60);
        }
    }
}

#[test]
fn tracking_release_uses_realised_pcm_on_the_same_clock() {
    let p = Plan::from_gestures(
        &[
            Span {
                first: 0,
                end: 3200,
                phone: "w",
                stress: false,
            },
            Span {
                first: 3200,
                end: 10900,
                phone: "a",
                stress: true,
            },
        ],
        Identity {
            seed: 31,
            pitch_hz: 206.,
            tract_scale: 1.,
        },
        Intent::default(),
        &CognitivePersona::new(PersonaId(31), "test", "in-memory"),
    )
    .unwrap();
    let a = shape();
    let mut w = shape();
    w.db.rotate_right(8);
    let make = || {
        Drive::capture_self_excited(
            0.,
            (Body::default(), this_voice::vibration::Tissue::default()),
            modal(),
            None,
            &p,
            |i| {
                let r = 1. - (i as f32 / 5500.).min(1.).powi(2);
                Geometry {
                    gap_m: 0.007 - 0.005 * r,
                    rounding: r,
                    width_m: 0.042 - 0.011 * r,
                    jaw: 0.32 - 0.23 * r,
                    back: 0.65 * r,
                    ..OPEN
                }
            },
            |s| Some(if s == "w" { &w } else { &a }),
        )
        .unwrap()
    };
    assert!(matches!(
        make().with_glide_tracking(0.5),
        Err(Error::Control)
    ));
    let linked = || make().with_connected_voicing();
    for bad in [1.01, -0.01, f64::NAN] {
        assert!(matches!(
            linked().with_glide_tracking(bad),
            Err(Error::Control)
        ));
    }
    let profiles = [
        Profile::default(),
        Profile {
            glide: 0.9,
            ..Profile::default()
        },
    ];
    let left = linked();
    let right = linked().with_glide_tracking(0.55).unwrap();
    let raw = left.render(&profiles).unwrap();
    assert_eq!(
        linked()
            .with_glide_tracking(0.)
            .unwrap()
            .render(&profiles)
            .unwrap(),
        raw
    );
    assert!(right.render(&profiles).unwrap() != raw);
    same_source(&left, &right, p.samples());
    let coupled = || linked().with_glide_tracking(0.55).unwrap();
    let before = right.render(&profiles).unwrap();
    assert!(
        coupled()
            .with_release_resonance(0.)
            .unwrap()
            .render(&profiles)
            .unwrap()
            == before
    );
    assert!(linked().with_release_resonance(1.).is_err());
    assert!(coupled().with_release_resonance(f64::NAN).is_err());
    assert!(
        coupled()
            .with_release_resonance(1.)
            .unwrap()
            .with_glide_tracking(0.)
            .is_err()
    );
    let right = right.with_release_resonance(0.9).unwrap();
    assert!(right.render(&profiles).unwrap() != before);
    same_source(&left, &right, p.samples());
    let picked = right.select_with_register(&profiles).unwrap();
    assert_eq!(picked.proof.scales.len(), 4);
    assert_eq!(picked.pcm.len(), p.samples() as usize);
    assert!(
        picked
            .trials
            .iter()
            .all(|trial| picked.cost <= *trial + 1e-6)
    );
}

#[test]
fn adaptive_capture_bypasses_at_zero_and_cannot_voice_a_whisper() {
    use this_voice::vibration::{Adaptation, Tissue};
    let e = shape();
    for whisper in [true, false] {
        let p = plan(false, whisper);
        let b = Body::default();
        let tissue = Tissue::default();
        let make = |options| {
            Drive::capture_adaptive(
                0.,
                (b, tissue, options),
                modal(),
                None,
                &p,
                |_| OPEN,
                |_| Some(&e),
            )
        };
        for bad in [
            Adaptation {
                load: -0.01,
                ..Default::default()
            },
            Adaptation {
                carry: 1.1,
                ..Default::default()
            },
            Adaptation {
                recruitment: f64::NAN,
                ..Default::default()
            },
        ] {
            assert!(matches!(make(bad), Err(Error::Control)));
        }
        let plain =
            Drive::capture_self_excited(0., (b, tissue), modal(), None, &p, |_| OPEN, |_| Some(&e))
                .unwrap();
        let zero = make(Adaptation::default()).unwrap();
        same_source(&plain, &zero, p.samples());
        let d = make(Adaptation {
            load: 1.,
            recruitment: 1.,
            carry: 1.,
        })
        .unwrap();
        let mut varied = false;
        for i in 0..p.samples() as usize {
            let f = d.vibration(i).unwrap();
            let s = d.physiology(i).unwrap();
            assert!(f.effective_tension_n.is_finite() && f.contact_work_j >= 0.);
            let ratio = f.effective_tension_n / s.tension_n;
            assert!((0.79..1.50).contains(&ratio));
            if whisper {
                assert!(f.crossing.is_none());
            }
            if f.crossing.is_some() && (ratio - 1.).abs() > 0.05 {
                varied = true;
            }
        }
        assert_eq!(varied, !whisper);
    }
}

#[test]
fn coupled_input_port_has_bounded_work_and_preserves_a_whisper() {
    use this_voice::{
        radiation::Interaction,
        vibration::{Adaptation, Tissue},
    };
    let env = shape();
    for whisper in [false, true] {
        let p = plan(false, whisper);
        let b = Body::default();
        let tissue = Tissue::default();
        let make = |options, register| {
            Drive::capture_interacting(
                0.,
                (b, tissue, Adaptation::default(), options),
                register,
                None,
                &p,
                |_| OPEN,
                |_| Some(&env),
            )
        };
        let on = Interaction {
            oral: 0.22,
            flow_anchor: true,
            stop_carry: 0.8,
            lead: 0.65,
        };
        for bad in [
            Interaction {
                oral: f64::NAN,
                ..on
            },
            Interaction { lead: -0.01, ..on },
            Interaction {
                stop_carry: 1.02,
                ..on
            },
        ] {
            assert!(matches!(make(bad, modal()), Err(Error::Control)));
        }
        let mut no_tube = modal();
        no_tube.motion.coupling.airway_m = None;
        assert!(matches!(make(on, no_tube), Err(Error::Control)));
        let old = Drive::capture_self_excited(
            0.,
            (b, tissue),
            modal(),
            None,
            &p,
            |_| OPEN,
            |_| Some(&env),
        )
        .unwrap();
        let zero = make(Interaction::default(), modal()).unwrap();
        let profiles = vec![Profile::default(); p.spans().len()];
        same_source(&old, &zero, p.samples());
        assert_eq!(old.render(&profiles), zero.render(&profiles));
        let phase = make(
            Interaction {
                flow_anchor: true,
                ..Default::default()
            },
            modal(),
        )
        .unwrap();
        same_source(&old, &phase, p.samples());
        assert_eq!(
            old.render(&profiles).unwrap() == phase.render(&profiles).unwrap(),
            whisper
        );
        let d = make(on, modal()).unwrap();
        let mut work = 0.;
        let mut crossings = 0;
        for i in 0..p.samples() as usize {
            let x = d.physiology(i).unwrap();
            let q = f64::from(d.state(i).unwrap().flow_m3_s);
            let residual = q - x.glottal_m2 * (2. * x.transglottal_pa / 1.2).sqrt();
            assert!(residual.abs() < 1e-10);
            work += x.oral_ac_pa * q / f64::from(RATE);
            assert!(work >= -1e-10);
            crossings += usize::from(d.vibration(i).unwrap().crossing.is_some());
        }
        assert!(work > 0.);
        assert_eq!(crossings == 0, whisper);
        assert_eq!(d.render(&profiles).unwrap().len(), p.samples() as usize);
    }
}
