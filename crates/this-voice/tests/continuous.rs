use this_voice::*;

const ID: Identity = Identity {
    pitch_hz: 184.,
    tract_scale: 1.,
    seed: 31,
};
const G: Geometry = Geometry {
    gap_m: 0.005,
    width_m: 0.038,
    jaw: 0.25,
    rounding: 0.2,
    tip: 0.4,
    blade: 0.5,
    back: 0.,
};
fn test_persona() -> CognitivePersona {
    CognitivePersona::new(PersonaId(31), "test", "in-memory")
}
fn spans<'a>(phones: &[&'a str]) -> Vec<Span<'a>> {
    phones
        .iter()
        .enumerate()
        .map(|(i, &phone)| Span {
            first: i as u32 * 2205,
            end: (i + 1) as u32 * 2205,
            phone,
            stress: false,
        })
        .collect()
}
fn dry(n: usize) -> Vec<i16> {
    (0..n).map(|i| (i % 29) as i16 * 230 - 3220).collect()
}
fn render(p: &Plan<'_>, geometry: Geometry) -> Vec<f32> {
    let mut src = p.source();
    let out = (0..p.samples())
        .map(|_| src.step(geometry).unwrap().pcm)
        .collect();
    assert!(matches!(src.step(geometry), Err(Error::Clock)));
    out
}
#[test]
fn exact_absolute_clock_and_bounded_proofs() {
    let mut v = spans(&["a", "p", "ɛ̃", "s", "a", "l", "wa"]);
    let b = dry(2205 * v.len());
    let persona = test_persona();
    let plan = Plan::solve(
        &b,
        &v,
        ID,
        Intent {
            rate_milli: 1317,
            ..Intent::default()
        },
        &persona,
    )
    .unwrap();
    assert_eq!(plan.samples(), ((b.len() * 1000 + 658) / 1317) as u32);
    for (i, s) in plan.spans().iter().enumerate() {
        assert_eq!(s.first, (v[i].first * 1000 + 658) / 1317);
        if i > 0 {
            let r = plan.overlap_radii()[i - 1];
            assert!(2 * r <= s.end - s.first)
        }
    }
    assert_eq!(plan.proof().scales[0].proved, 1);
    assert_eq!(plan.proof().scales[1].proved, 6);
    v[2].first += 1;
    assert!(matches!(
        Plan::solve(&b, &v, ID, Intent::default(), &persona),
        Err(Error::Partition)
    ));
}
#[test]
fn memory_survives_blocks_and_equal_phone_boundaries() {
    let b = dry(4410);
    let persona = test_persona();
    let p = Plan::solve(&b, &spans(&["a", "a"]), ID, Intent::default(), &persona).unwrap();
    let q = Plan::solve(
        &b,
        &[Span {
            first: 0,
            end: 4410,
            phone: "a",
            stress: false,
        }],
        ID,
        Intent::default(),
        &persona,
    )
    .unwrap();
    let expected = render(&q, G);
    let mut s = p.source();
    for block in expected.chunks(127) {
        for x in block {
            assert_eq!(s.step(G).unwrap().pcm, *x)
        }
    }
    assert!(expected[2195..2215].iter().any(|x| x.abs() > 1e-4));
    assert_ne!(
        expected,
        render(
            &p,
            Geometry {
                gap_m: 0.001,
                jaw: 0.05,
                ..G
            }
        )
    );
    let other = dry(4410).into_iter().map(|v| -v).collect::<Vec<_>>();
    let r = Plan::solve(&other, &spans(&["a", "a"]), ID, Intent::default(), &persona).unwrap();
    assert_ne!(expected, render(&r, G));
}
#[test]
fn invalid_controls_geometry_and_unsupported_phones_refuse() {
    let persona = test_persona();
    let b = dry(2205);
    let try_plan =
        |v: &'static str, intent: Intent| Plan::solve(&b, &spans(&[v]), ID, intent, &persona);
    assert!(matches!(
        try_plan("?", Intent::default()),
        Err(Error::Unsupported)
    ));
    assert!(matches!(
        try_plan("sil", Intent::default()),
        Err(Error::Signal)
    ));
    for intensity in [f32::NAN, f32::INFINITY, 0., 2.] {
        assert!(matches!(
            try_plan(
                "a",
                Intent {
                    intensity,
                    ..Intent::default()
                }
            ),
            Err(Error::Control)
        ));
    }
    let p = try_plan("a", Intent::default()).unwrap();
    let mut src = p.source();
    assert!(matches!(
        src.step(Geometry {
            gap_m: f32::NAN,
            ..G
        }),
        Err(Error::Geometry)
    ));
    assert_eq!(src.position(), 0);
}
#[test]
fn nasal_port_whisper_rests_and_held_out_controls() {
    let v = spans(&["sil", "n", "ɑ̃", "s", "ɛ", "m", "p", "o", "sil"]);
    let mut b = dry(2205 * v.len());
    b[..2205].fill(0);
    b[8 * 2205..].fill(0);
    let persona = test_persona();
    for intent in [
        Intent::default(),
        Intent {
            whisper: true,
            ..Intent::default()
        },
        Intent {
            arousal: 0.63,
            projection: 0.5,
            question: true,
            rate_milli: 1450,
            ..Intent::default()
        },
    ] {
        let p = Plan::solve(&b, &v, ID, intent, &persona).unwrap();
        let mut s = p.source();
        for span in p.spans() {
            for i in span.first..span.end {
                let sample = s.step(G).unwrap();
                assert!(
                    sample.pcm.abs() < 1. && sample.pressure_pa >= 0. && sample.flow_m3_s >= 0.
                );
                if intent.whisper {
                    assert_eq!(sample.f0_hz, 0.)
                }
                if span.phone == "sil" {
                    assert_eq!(sample.pcm, 0.)
                }
                if i == (span.first + span.end) / 2 && span.phone == "n" {
                    assert!(sample.velum > 0.95)
                }
            }
        }
    }
}

const COUPLED: [Branch; 4] = [
    Branch::Coupled,
    Branch::WithoutDirect,
    Branch::WithoutDrive,
    Branch::WithoutJetResidual,
];
const SINGLE: [Branch; 5] = [
    Branch::SingleSource,
    Branch::Resonances,
    Branch::Release,
    Branch::Cascade,
    Branch::Constriction,
];

fn branch_pcm(p: &Plan<'_>, branch: Branch) -> Vec<f32> {
    let mut source = p.branch(branch).unwrap();
    (0..p.samples())
        .map(|_| source.step(G).unwrap().pcm)
        .collect()
}

#[test]
fn gestures_have_no_waveform_and_never_fall_back_to_an_incident_signal() {
    let v = spans(&["a", "s", "n", "i", "k", "o"]);
    let persona = test_persona();
    for whisper in [true, false] {
        let intent = Intent {
            whisper,
            ..Intent::default()
        };
        let p = Plan::from_gestures(&v, ID, intent, &persona).unwrap();
        for branch in COUPLED {
            assert!(matches!(p.branch(branch), Err(Error::MissingExcitation)));
        }
        let mut b = dry(p.samples() as usize);
        let reference = branch_pcm(&p, Branch::Constriction);
        assert!(reference.iter().any(|x| x.abs() > 1e-4));
        assert_eq!(reference, render(&p, G));
        // Change every interior value and preserve zero steps at the edges.
        for s in &v {
            b[s.first as usize] = 0;
            b[(s.end - 1) as usize] = 0;
        }
        let opposite: Vec<_> = b.iter().map(|&x| -x).collect();
        let a = Plan::solve(&b, &v, ID, intent, &persona).unwrap();
        let c = Plan::solve(&opposite, &v, ID, intent, &persona).unwrap();
        assert_eq!(a.overlap_radii(), p.overlap_radii());
        assert_eq!(c.overlap_radii(), p.overlap_radii());
        for branch in SINGLE {
            let expected = branch_pcm(&p, branch);
            assert_eq!(expected, branch_pcm(&a, branch));
            assert_eq!(expected, branch_pcm(&c, branch));
        }
        assert_ne!(render(&a, G), render(&c, G));
        if whisper {
            // In the legacy condition the jet still receives dry PCM.
            assert_eq!(
                branch_pcm(&a, Branch::WithoutJetResidual),
                branch_pcm(&c, Branch::WithoutJetResidual)
            );
        } else {
            for branch in &COUPLED[1..] {
                assert_ne!(branch_pcm(&a, *branch), render(&a, G));
            }
        }
    }
}

#[test]
fn constriction_uses_internal_contact_even_when_lips_stay_open() {
    let p = Plan::from_gestures(
        &spans(&["i", "t", "a"]),
        ID,
        Intent::default(),
        &test_persona(),
    )
    .unwrap();
    let mut a = p.source();
    let mut b = p.source();
    let open = Geometry {
        gap_m: 0.012,
        tip: 0.,
        blade: 0.,
        back: 0.,
        ..G
    };
    let contact = Geometry { tip: 1., ..open };
    let mut different = false;
    for i in 0..p.samples() {
        let x = a.step(open).unwrap();
        let y = b.step(contact).unwrap();
        assert!(y.aperture_m2 <= x.aperture_m2);
        if i == 1102 {
            assert!(y.aperture_m2 < x.aperture_m2)
        }
        if i == 3307 {
            assert_eq!(x.aperture_m2, 0.)
        }
        if i > 4410 {
            different |= x.flow_m3_s != y.flow_m3_s;
        }
    }
    assert!(different);
}

#[test]
fn gesture_clock_checks_rests_and_extreme_schedules() {
    let persona = test_persona();
    for items in [&["sil"][..], &[], &["a", "unregistered"]] {
        assert!(Plan::from_gestures(&spans(items), ID, Intent::default(), &persona).is_err());
    }
    let huge = [Span {
        first: 0,
        end: u32::MAX,
        phone: "i",
        stress: false,
    }];
    assert!(matches!(
        Plan::from_gestures(&huge, ID, Intent::default(), &persona),
        Err(Error::Clock)
    ));
    let v = spans(&["sil", "u", "s", "t", "ɛ̃", "n", "e", "sil"]);
    for rate_milli in [650, 1000, 1550] {
        let p = Plan::from_gestures(
            &v,
            ID,
            Intent {
                rate_milli,
                whisper: true,
                ..Intent::default()
            },
            &persona,
        )
        .unwrap();
        let mut source = p.source();
        for span in p.spans() {
            for _ in span.first..span.end {
                let s = source.step(G).unwrap();
                assert_eq!(s.f0_hz, 0.);
                if span.phone == "sil" {
                    assert_eq!(s.pcm, 0.);
                }
            }
        }
        assert_eq!(source.position(), p.samples());
    }
}

#[test]
fn all_interventions_are_distinct_and_versioned() {
    let mut ids = std::collections::BTreeSet::new();
    for branch in COUPLED.into_iter().chain(SINGLE) {
        assert!(ids.insert(branch.revision()));
        assert!(branch.revision().ends_with("/1"));
    }
}

mod radiation_feedback {
    use super::*;
    use this_voice::radiation::{Diphone, Drive, Envelope, Phonation, Profile, Section};
    fn e(center: f64) -> Envelope {
        Envelope {
            db: std::array::from_fn(|i| -12. * (1. + ((i as f64 - center) / 3.).powi(2)).log10()),
            level: -20.,
            onset: [0.; 160],
            offset: [0.; 160],
        }
    }
    const CANDIDATES: [Profile; 3] = [
        Profile {
            contrast: 1.,
            tilt: 0.,
            glide: 1.,
            breath: 1.,
            focus: 0.,
        },
        Profile {
            contrast: 1.6,
            tilt: -2.,
            glide: 0.8,
            breath: 1.7,
            focus: 3.,
        },
        Profile {
            contrast: 0.9,
            tilt: 2.,
            glide: 1.55,
            breath: 3.7,
            focus: 4.,
        },
    ];

    #[test]
    fn pulse_and_jet_are_reproducible_without_retiming_the_rig() {
        let schedule = spans(&["a", "s", "i", "d", "ø", "sil"]);
        let p = Plan::from_gestures(&schedule, ID, Intent::default(), &test_persona()).unwrap();
        let (a, jet) = (e(8.), e(120.));
        let shape = |s: &str| Some(if s == "s" { &jet } else { &a });
        let capture = |mode| Drive::capture_with(mode, &p, |_| G, shape).unwrap();
        let controls = [CANDIDATES[0]; 6];
        let original = Drive::capture(&p, |_| G, shape)
            .unwrap()
            .render(&controls)
            .unwrap();
        assert_eq!(
            original,
            capture(Phonation::Original).render(&controls).unwrap()
        );
        let separated = capture(Phonation::FlowSeparated).render(&controls).unwrap();
        let pulse = capture(Phonation::FlowPulse);
        let by_flow = pulse.render(&controls).unwrap();
        assert_ne!(original, separated);
        assert_ne!(separated, by_flow);
        assert_eq!(by_flow, pulse.render(&controls).unwrap());
        let result = pulse.select(&CANDIDATES).unwrap();
        assert!(result.trials.iter().all(|v| result.cost <= v + 1e-6));
        assert_eq!(result.pcm.len(), p.samples() as usize);
        for s in p.spans() {
            assert_eq!(
                result.pcm[s.first as usize..s.end as usize]
                    .iter()
                    .all(|&x| x == 0),
                s.phone == "sil"
            );
        }
    }

    #[test]
    fn directed_accent_preserves_clock_and_rejects_non_vowels() {
        use this_voice::radiation::Phrasing;
        let mut v = spans(&["sil", "v", "u", "m", "ə", "s", "j", "ø", "ʒ", "wa", "sil"]);
        for k in [2, 7, 9] {
            v[k].stress = true;
        }
        let shape = e(6.);
        for question in [false, true] {
            let p = Plan::from_gestures(
                &v,
                ID,
                Intent {
                    question,
                    ..Intent::default()
                },
                &test_persona(),
            )
            .unwrap();
            let make = |focus, strength| {
                Drive::capture_phrased(
                    0.13,
                    Phrasing { focus, strength },
                    &p,
                    |_| G,
                    |_| Some(&shape),
                )
            };
            for i in [0, 1, 3, v.len(), usize::MAX] {
                assert!(matches!(make(Some(i), 0.7), Err(Error::Control)));
            }
            for bad in [-0.01, 1.01, f64::NAN] {
                assert!(matches!(make(Some(2), bad), Err(Error::Control)));
            }
            let render = |i| {
                let pcm = make(i, 0.65).unwrap().render(&[CANDIDATES[0]; 11]).unwrap();
                assert_eq!(pcm.len(), p.samples() as usize);
                assert!(pcm[..2205].iter().chain(&pcm[22050..]).all(|&x| x == 0));
                assert!(pcm.iter().all(|&x| x != i16::MIN && x != i16::MAX));
                pcm
            };
            assert_eq!(render(Some(2)), render(Some(2)));
            assert_ne!(render(Some(2)), render(None));
            assert_ne!(render(Some(2)), render(Some(7)));
        }
    }

    #[test]
    fn inertial_drive_handles_pressure_whisper_and_glides_on_the_same_clock() {
        let v = spans(&["sil", "a", "m", "ʁ", "wa", "s", "ɛ", "sil"]);
        let (open, narrow) = (e(8.), e(4.));

        for whisper in [false, true] {
            let plan = Plan::from_gestures(
                &v,
                ID,
                Intent {
                    whisper,
                    ..Intent::default()
                },
                &test_persona(),
            )
            .unwrap();
            let make = |load| {
                Drive::capture_inertial(
                    load,
                    &plan,
                    |_| G,
                    |p| Some(if p == "w" { &narrow } else { &open }),
                )
            };
            for invalid in [f64::NAN, -0.02, 0.21] {
                assert!(matches!(make(invalid), Err(Error::Control)));
            }
            let connected = |load| {
                make(load)
                    .unwrap()
                    .with_connected_voicing()
                    .with_tract_phase()
            };
            let profiles = [CANDIDATES[0]; 8];
            let no_load = connected(0.);
            let loaded = connected(0.13);
            let out = loaded.render(&profiles).unwrap();
            let radiated = connected(0.13).with_radiated_aspiration();
            let filtered = radiated.render(&profiles).unwrap();
            assert_eq!(out == filtered, whisper);
            assert_eq!(out == no_load.render(&profiles).unwrap(), whisper);
            assert_eq!(out, loaded.render(&profiles).unwrap());
            assert!(out[2205..7 * 2205].iter().any(|&v| v != 0));
            assert!(out[..2205].iter().chain(&out[7 * 2205..]).all(|&v| v == 0));
            assert_eq!(out.len(), plan.samples() as usize);
            let selection = radiated.select_with_continuity(&CANDIDATES).unwrap();
            assert!(selection.trials.iter().all(|&c| selection.cost <= c));
            assert_eq!(selection.proof.scales.len(), 4);
            let chosen = if selection.refined {
                selection
                    .proposed
                    .iter()
                    .map(|&i| CANDIDATES[i])
                    .collect::<Vec<_>>()
            } else {
                vec![CANDIDATES[selection.whole]; v.len()]
            };
            assert_eq!(selection.pcm, radiated.render(&chosen).unwrap());
        }
    }

    #[test]
    fn turbulence_is_reproducible_but_not_identical_between_schedules() {
        let jet = e(115.);
        let first = spans(&["s", "a", "f", "i"]);
        let mut second = first.clone();
        second[2].end -= 400;
        second[3].first -= 400;
        let sound = |v: &[Span], connected| {
            let plan = Plan::from_gestures(v, ID, Intent::default(), &test_persona()).unwrap();
            let drive = Drive::capture_inertial(0., &plan, |_| G, |_| Some(&jet)).unwrap();
            let drive = if connected {
                drive.with_connected_voicing()
            } else {
                drive
            };
            drive.render(&[CANDIDATES[0]; 4]).unwrap()[300..1100].to_vec()
        };
        assert_eq!(sound(&first, false), sound(&second, false));
        assert_eq!(sound(&first, true), sound(&first, true));
        assert_ne!(sound(&first, true), sound(&second, true));
    }

    #[test]
    fn bounded_flow_tracks_question_on_the_rendered_last_vowel() {
        let a = e(8.);
        let schedule = [Span {
            first: 0,
            end: RATE / 2,
            phone: "a",
            stress: true,
        }];
        let measure = |question: bool| {
            let p = Plan::from_gestures(
                &schedule,
                ID,
                Intent {
                    question,
                    ..Intent::default()
                },
                &test_persona(),
            )
            .unwrap();
            let drive =
                Drive::capture_with(Phonation::BoundedFlow, &p, |_| G, |_| Some(&a)).unwrap();
            let mut consecutive = 0;
            let mut previous = None::<f64>;
            for n in 0..p.samples() {
                let f0 = drive.state(n as usize).unwrap().f0_hz;
                let period = (f0 > 0.).then(|| f64::from(RATE) / f64::from(f0));
                if let (Some(a), Some(b)) = (previous, period) {
                    // The state exposes F0 as f32. Allow rounding when inverting it.
                    assert!((a - b).abs() <= 0.0121, "period jump at {n}");
                    consecutive += 1;
                }
                previous = period;
            }
            assert!(consecutive > p.samples() * 9 / 10);
            let sel = drive.select(&CANDIDATES).unwrap();
            let wav = this_audio_diagnostics::mono_pcm16_wav(RATE, &sel.pcm).unwrap();
            let analysis = this_audio_diagnostics::analyze_wav(&wav).unwrap();
            let mut observed = Vec::new();
            for f in analysis
                .frames()
                .iter()
                .filter(|f| f.seconds >= 0.42 && f.seconds <= 0.46)
            {
                let pitch = f.f0_hz_candidate.expect("voiced tail");
                let n = (f.seconds * f64::from(RATE)).round() as usize;
                let expected = f64::from(drive.state(n).unwrap().f0_hz);
                assert!(
                    (12. * (pitch / expected).log2()).abs() < 1.25,
                    "{pitch} vs {expected}"
                );
                observed.push(pitch);
            }
            assert_eq!(observed.len(), 3);
            observed.iter().sum::<f64>() / observed.len() as f64
        };
        assert!(measure(true) > 1.3 * measure(false));
    }

    #[test]
    fn jet_waits_for_a_physical_outlet_on_the_original_clock() {
        let schedule = spans(&["a", "p", "a", "sil"]);
        let p = Plan::from_gestures(&schedule, ID, Intent::default(), &test_persona()).unwrap();
        let end = p.spans()[1].end;
        let shape = e(10.);
        let run = |open| {
            let drive = Drive::capture_with(
                Phonation::BoundedFlow,
                &p,
                |n| {
                    if n >= p.spans()[1].first && n < open {
                        Geometry { gap_m: -0.001, ..G }
                    } else {
                        G
                    }
                },
                |_| Some(&shape),
            )
            .unwrap()
            .with_tract_release()
            .with_outlet();
            let charged = (end - 350..end).any(|n| {
                let state = drive.state(n as usize).unwrap();
                state.aperture_m2 == 0. && state.flow_m3_s > 0.
            });
            let x = drive.render(&[CANDIDATES[1]; 4]).unwrap();
            assert_eq!(x.len(), p.samples() as usize);
            assert_eq!(x, drive.render(&[CANDIDATES[1]; 4]).unwrap());
            assert!(x[p.spans()[3].first as usize..].iter().all(|&s| s == 0));
            (x, charged)
        };
        let (early, _) = run(end - 882);
        let (late, charged) = run(end);
        assert!(charged);
        let end = end as usize;
        let energy = |x: &[i16]| x.iter().map(|&s| i64::from(s).pow(2)).sum::<i64>();
        assert!(energy(&early[end - 600..end]) > 1_000_000);
        assert_eq!(energy(&late[end - 600..end]), 0);
        assert!(energy(&late[end..end + 400]) > 1_000_000);
    }

    #[test]
    fn dorsal_place_moves_with_the_next_vowel_even_for_flat_input_envelopes() {
        let mut shape = e(10.);
        shape.db.fill(-22.);
        let center = |vowel| {
            let schedule = spans(&["a", "k", vowel]);
            let p = Plan::from_gestures(&schedule, ID, Intent::default(), &test_persona()).unwrap();
            let drive = Drive::capture_with(Phonation::BoundedFlow, &p, |_| G, |_| Some(&shape))
                .unwrap()
                .with_outlet();
            let result = drive.select(&CANDIDATES).unwrap();
            assert!(result.cost <= result.trials[result.whole] + 1e-9);
            let end = p.spans()[1].end as usize;
            let window: Vec<_> = result.pcm[end - 705..end]
                .iter()
                .map(|&s| f64::from(s))
                .collect();
            let spectrum = this_audio_diagnostics::hann_amplitudes(&window, 1024).unwrap();
            let bin = spectrum
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap()
                .0;
            bin as f64 * f64::from(RATE) / 1024.
        };
        let (back, front) = (center("u"), center("i"));
        assert!(back < 2000. && front > 2700., "back {back}, front {front}");
    }

    #[test]
    fn identical_envelopes_still_separate_tongue_tip_and_dorsal_releases() {
        let source = e(17.);
        let ratio = |phone, vowel, gap| {
            let schedule = spans(&["a", phone, vowel]);
            let p = Plan::from_gestures(&schedule, ID, Intent::default(), &test_persona()).unwrap();
            let drive = Drive::capture_with(
                Phonation::AccentedFlow,
                &p,
                |_| Geometry { gap_m: gap, ..G },
                |_| Some(&source),
            )
            .unwrap()
            .with_tract_release();
            let pcm = drive.render(&[CANDIDATES[0]; 3]).unwrap();
            let s = p.spans()[1];
            let end = s.end as usize;
            let burst = &pcm[end - 882..end];
            let samples: Vec<_> = burst.iter().map(|&x| f64::from(x)).collect();
            let magnitudes = this_audio_diagnostics::hann_amplitudes(&samples, 1024).unwrap();
            let energy = |lo, hi| {
                magnitudes
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| (lo..hi).contains(&(k * RATE as usize / 1024)))
                    .map(|(_, x)| x * x)
                    .sum::<f64>()
            };
            energy(3500, 8000) / energy(700, 3000).max(1e-12)
        };
        for vowel in ["a", "u", "i"] {
            let dorsal = ratio("k", vowel, 0.005);
            let tip = ratio("t", vowel, 0.005);
            assert!(tip > 2. * dorsal, "{vowel}: {tip} vs {dorsal}");
        }
    }

    #[test]
    fn phonation_feedback_checks_the_realised_waveform_and_preserves_the_old_path() {
        use this_audio_diagnostics::auditory::phonation::Expectation::*;
        use this_voice::radiation::phonation_target;
        for phone in ["ɛ̃", "i", "n", "j"] {
            assert_eq!(phonation_target(phone, false), Some(Voiced));
            assert_eq!(phonation_target(phone, true), Some(Whisper));
        }
        assert_eq!(phonation_target("ʒ", false), Some(VoicedFricative));
        assert_eq!(phonation_target("z", true), Some(Unvoiced));
        assert_eq!(phonation_target("ʃ", false), Some(Unvoiced));
        assert_eq!(phonation_target("sil", false), Some(Quiet));
        for phone in ["p", "b", "ʁ", "unknown"] {
            assert_eq!(phonation_target(phone, false), None);
        }
        let a = e(40.);
        let mut penalized = false;
        for whisper in [true, false] {
            let plan = Plan::from_gestures(
                &spans(&["s", "a", "v", "ɑ̃"]),
                ID,
                Intent {
                    whisper,
                    ..Intent::default()
                },
                &test_persona(),
            )
            .unwrap();
            let drive =
                Drive::capture_with(Phonation::BoundedFlow, &plan, |_| G, |_| Some(&a)).unwrap();
            let baseline = drive.select(&CANDIDATES).unwrap();
            let trial = drive.select_with_phonation(&CANDIDATES).unwrap();
            assert!(trial.trials.iter().all(|&x| x >= trial.cost));
            for (i, &profile) in CANDIDATES.iter().enumerate() {
                let pcm = drive.render(&[profile; 4]).unwrap();
                let bytes = this_audio_diagnostics::mono_pcm16_wav(44100, &pcm).unwrap();
                let track =
                    this_audio_diagnostics::auditory::phonation::measure_wav(&bytes).unwrap();
                let mut expected = 0.;
                for span in spans(&["s", "a", "v", "ɑ̃"]) {
                    let heard = track.region(span.first, span.end).unwrap();
                    let goal = phonation_target(span.phone, whisper).unwrap();
                    expected += 4. * heard.loss(goal).unwrap() / 4.;
                }
                let actual = trial.trials[i] - baseline.trials[i];
                assert!(
                    (actual - expected).abs() < 1e-8,
                    "{whisper} {actual} {expected}"
                );
                penalized |= actual > 0.;
            }
            let controls = trial
                .proposed
                .iter()
                .map(|&i| CANDIDATES[if trial.refined { i } else { trial.whole }])
                .collect::<Vec<_>>();
            assert_eq!(drive.render(&controls).unwrap(), trial.pcm);
            assert_eq!(trial.pcm.len(), plan.samples() as usize);
            assert_eq!(baseline.pcm, drive.select(&CANDIDATES).unwrap().pcm);
        }
        assert!(penalized);
    }

    #[test]
    fn tract_changes_emitted_samples_on_the_existing_geometry_clock() {
        use this_voice::radiation::Cavities;
        let shape = e(25.);
        for whisper in [true, false] {
            let plan = Plan::from_gestures(
                &spans(&["a", "ɑ̃", "m", "ɛ", "s"]),
                ID,
                Intent {
                    whisper,
                    ..Intent::default()
                },
                &test_persona(),
            )
            .unwrap();
            let make = |geometry| {
                Drive::capture_with(
                    Phonation::BoundedFlow,
                    &plan,
                    |_| geometry,
                    |_| Some(&shape),
                )
                .unwrap()
            };
            for invalid in [-0.01, 1.001, f64::NAN, f64::INFINITY] {
                assert!(matches!(
                    make(G).with_cavities(invalid, Cavities::Coupled),
                    Err(Error::Control)
                ));
                assert!(matches!(
                    make(G).with_flow_spectrum(invalid),
                    Err(Error::Control)
                ));
            }
            let profiles = [CANDIDATES[0]; 5];
            let base = make(G).render(&profiles).unwrap();
            let zero = make(G)
                .with_cavities(0., Cavities::Coupled)
                .unwrap()
                .with_flow_spectrum(0.)
                .unwrap();
            assert_eq!(zero.render(&profiles).unwrap(), base);
            let resonant = |g, m| make(g).with_cavities(0.55, m).unwrap();
            let oral = resonant(G, Cavities::Oral).render(&profiles).unwrap();
            let coupled = resonant(G, Cavities::Coupled).render(&profiles).unwrap();
            let relative = resonant(G, Cavities::Relative).render(&profiles).unwrap();
            assert_ne!(base, coupled);
            assert_ne!(relative, coupled);
            assert_ne!(&oral[2400..5900], &coupled[2400..5900]);
            let moved = Geometry { tip: 0.9, ..G };
            // Tip is absent from the old common frequency stretch. With a
            // fixed shape, movement still reaches the final pressure signal.
            assert_ne!(
                relative,
                resonant(moved, Cavities::Relative)
                    .render(&profiles)
                    .unwrap()
            );
            let drive = resonant(G, Cavities::Relative)
                .with_flow_spectrum(0.45)
                .unwrap();
            let updated = drive.render(&profiles).unwrap();
            assert_eq!(updated == relative, whisper);
            for n in 0..plan.samples() as usize {
                let x = drive.state(n).unwrap();
                let y = zero.state(n).unwrap();
                assert_eq!(
                    (x.flow_m3_s, x.f0_hz, x.velum),
                    (y.flow_m3_s, y.f0_hz, y.velum)
                );
            }
            let selected = drive.select_with_phonation(&CANDIDATES).unwrap();
            assert_eq!(selected.proof.scales.len(), 4);
            assert_eq!(selected.pcm.len(), base.len());
            assert!(selected.trials.iter().all(|&x| x >= selected.cost));
            let k: Vec<_> = selected
                .proposed
                .iter()
                .map(|&i| CANDIDATES[if selected.refined { i } else { selected.whole }])
                .collect();
            assert_eq!(drive.render(&k).unwrap(), selected.pcm);
        }
    }

    #[test]
    fn no_voicing_in_whisper_or_missing_nucleus_failure() {
        let a = e(40.);
        for (whisper, phones) in [(true, ["s", "a"]), (false, ["s", "f"])] {
            let p = Plan::from_gestures(
                &spans(&phones),
                ID,
                Intent {
                    whisper,
                    ..Intent::default()
                },
                &test_persona(),
            )
            .unwrap();
            for mode in [
                Phonation::FlowPulse,
                Phonation::AccentedFlow,
                Phonation::BoundedFlow,
            ] {
                let drive = Drive::capture_with(mode, &p, |_| G, |_| Some(&a)).unwrap();
                let result = drive.select(&CANDIDATES).unwrap();
                assert!(result.pcm.iter().any(|&v| v != 0));
                if whisper {
                    assert!((0..result.pcm.len()).all(|n| drive.state(n).unwrap().f0_hz == 0.));
                }
            }
        }
    }

    #[test]
    fn one_clock_per_candidate_proved_and_rechecked_after_refinement() {
        let mut schedule = spans(&["sil", "a", "p", "i", "s", "a", "sil"]);
        schedule[1].stress = true;
        let p = Plan::from_gestures(&schedule, ID, Intent::default(), &test_persona()).unwrap();
        let (a, b) = (e(10.), e(26.));
        let mut calls = 0;
        let drive = Drive::capture(
            &p,
            |n| {
                assert_eq!(n, calls);
                calls += 1;
                G
            },
            |s| Some(if s == "i" { &b } else { &a }),
        )
        .unwrap();
        assert_eq!(calls, p.samples());
        assert!(drive.state(calls as usize).is_none());
        let result = drive.select(&CANDIDATES).unwrap();
        assert_eq!(result.pcm.len(), calls as usize);
        assert!(
            result.pcm[..2205]
                .iter()
                .chain(&result.pcm[13230..])
                .all(|s| *s == 0)
        );
        assert!(result.pcm[2205..13230].iter().any(|s| *s != 0));
        assert_eq!(result.proof.scales.len(), 4);
        assert_eq!(result.proof.scales[3].parts, 5);
        assert!(
            result
                .proof
                .scales
                .iter()
                .all(|q| q.proved == q.parts && q.cut == 0)
        );
        assert!(result.trials.iter().all(|&x| x + 1e-6 >= result.cost));
        assert!(result.trials.windows(2).any(|w| w[0] != w[1]));
        let controls = result
            .proposed
            .iter()
            .map(|&i| CANDIDATES[if result.refined { i } else { result.whole }])
            .collect::<Vec<_>>();
        assert_eq!(drive.render(&controls).unwrap(), result.pcm);
        assert_eq!(drive.select(&CANDIDATES).unwrap().pcm, result.pcm);
    }
    #[test]
    fn rejected_inputs_and_out_of_bounds_controls() {
        let s = spans(&["p", "i"]);
        let p = Plan::from_gestures(&s, ID, Intent::default(), &test_persona()).unwrap();
        let shape = e(4.);
        assert!(matches!(
            Drive::capture(&p, |_| G, |_| None),
            Err(Error::Unsupported)
        ));
        assert!(matches!(
            Drive::capture(&p, |_| Geometry { jaw: f32::NAN, ..G }, |_| Some(&shape)),
            Err(Error::Geometry)
        ));
        let mut wrong = e(3.);
        wrong.db[3] = f64::NAN;
        assert!(matches!(
            Drive::capture(&p, |_| G, |_| Some(&wrong)),
            Err(Error::Control)
        ));
        let pcm = dry(p.samples() as usize);
        let old = Plan::solve(&pcm, &s, ID, Intent::default(), &test_persona()).unwrap();
        assert!(matches!(
            Drive::capture(&old, |_| G, |_| Some(&shape)),
            Err(Error::Control)
        ));
        let drive = Drive::capture(&p, |_| G, |_| Some(&shape)).unwrap();
        assert_eq!(drive.render(&[]), Err(Error::Control));
        assert_eq!(
            drive.render(
                &[Profile {
                    tilt: f64::INFINITY,
                    ..Profile::default()
                }; 2]
            ),
            Err(Error::Control)
        );
        assert!(matches!(
            drive.select(&CANDIDATES[..1]),
            Err(Error::Control)
        ));
    }
    #[test]
    fn silence_and_whisper_cannot_restore_periodic_excitation() {
        let p = Plan::from_gestures(
            &spans(&["wa", "s", "sil"]),
            ID,
            Intent {
                whisper: true,
                ..Intent::default()
            },
            &test_persona(),
        )
        .unwrap();
        let a = e(8.);
        let drive = Drive::capture(&p, |_| G, |_| Some(&a)).unwrap();
        assert!((0..p.samples()).all(|i| drive.state(i as usize).unwrap().f0_hz == 0.));
        let result = drive.render(&[Profile::default(); 3]).unwrap();
        assert!(result[..4410].iter().any(|v| *v != 0));
        assert!(result[4410..].iter().all(|v| *v == 0));
    }
    #[test]
    fn diphones_affect_transitions_and_replace_prior_context() {
        let p = Plan::from_gestures(
            &spans(&["t", "i", "a"]),
            ID,
            Intent::default(),
            &test_persona(),
        )
        .unwrap();
        let a = e(7.);
        let b = e(27.);
        let control = [Profile::default(); 3];
        let diphone = Diphone {
            weight: 1.,
            knots: std::array::from_fn(|_| Section {
                db: b.db,
                level: -30.,
                periodicity: 0.4,
            }),
        };
        let d = Drive::capture(&p, |_| G, |_| Some(&a)).unwrap();
        let baseline = d.render(&control).unwrap();
        let with = d
            .with_diphones(|x, y| {
                if (x, y) == ("t", "i") {
                    Some(&diphone)
                } else {
                    None
                }
            })
            .unwrap();
        let trial = with.render(&control).unwrap();
        assert_ne!(baseline, trial);
        assert_eq!(
            baseline,
            with.with_diphones(|_, _| None)
                .unwrap()
                .render(&control)
                .unwrap()
        );
        let invalid = Diphone {
            weight: 1.1,
            ..diphone
        };
        assert!(matches!(
            Drive::capture(&p, |_| G, |_| Some(&a))
                .unwrap()
                .with_diphones(|_, _| Some(&invalid)),
            Err(Error::Control)
        ));
    }
}
