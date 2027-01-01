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
