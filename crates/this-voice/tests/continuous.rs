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
