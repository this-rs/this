use std::f64::consts::TAU;
use this_audio_diagnostics::{
    BoundPartition, LabelProvenance, PhoneSpan, analyze_wav,
    auditory::{
        hear_wav,
        phonation::{Expectation::*, Finding::*, Track, measure_wav},
    },
    mono_pcm16_wav,
};

fn clip(rate: u32, signal: impl FnMut(f64) -> f64) -> Vec<u8> {
    let x = (0..rate / 2)
        .map(|i| i as f64 / rate as f64)
        .map(signal)
        .map(|x| (x * 16000.).round() as i16)
        .collect::<Vec<_>>();
    mono_pcm16_wav(rate, &x).unwrap()
}
fn measure(signal: impl FnMut(f64) -> f64) -> Track {
    measure_wav(&clip(16000, signal)).unwrap()
}
fn carrier(t: f64) -> f64 {
    let p = TAU * 200. * t;
    0.6 * p.sin() + 0.3 * (2. * p).sin() + 0.2 * (3. * p).sin()
}
fn noise() -> impl FnMut() -> f64 {
    let mut x = 42u32;
    move || {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        (x as i32 as f64) / (i32::MAX as f64)
    }
}

#[test]
fn known_harmonics_gain_polarity_and_missing_fundamental() {
    for rate in [8000, 11025, 22050, 44100, 48000, 96000] {
        let a = measure_wav(&clip(rate, carrier)).unwrap();
        let b = measure_wav(&clip(rate, |t| -0.25 * carrier(t))).unwrap();
        assert_eq!(a.whole().check(Voiced), Compatible);
        assert!(a.stationary());
        assert_eq!(a.full_scale_samples(), 0);
        for (x, y) in a.frames().iter().zip(b.frames()) {
            assert_eq!(x.kind, y.kind);
            assert!((x.f0_hz.unwrap() - 200.).abs() < 1.);
            assert!((x.dbfs - y.dbfs - 20. * 4f64.log10()).abs() < 0.01);
            assert!((x.harmonic_share.unwrap() - y.harmonic_share.unwrap()).abs() < 0.001);
        }
    }
    let missing = measure(|t| {
        let p = TAU * 190. * t;
        0.5 * (2. * p).sin() + 0.4 * (3. * p).sin() + 0.3 * (4. * p).sin()
    });
    assert!((missing.whole().median_f0_hz.unwrap() - 190.).abs() < 1.);
    let glide = measure(|t| carrier(t + 0.3 * t * t));
    assert!(!glide.stationary());
    assert_eq!(glide.whole().check(Voiced), Compatible);
}

#[test]
fn reject_tones_and_silence_as_whisper_or_voiced_speech() {
    for hz in [210., 1000., 5100.] {
        let tone = measure(|t| (TAU * hz * t).sin());
        let a = tone.whole();
        assert_eq!(a.tonal, a.windows());
        assert_eq!(a.check(Voiced), Contradicted);
        assert_eq!(a.check(Whisper), Contradicted);
        assert!(tone.frames().iter().all(|f| f.f0_hz.is_none()));
    }
    for dc in [0., 0.4] {
        let quiet = measure(|_| dc).whole();
        assert_eq!(quiet.check(Quiet), Compatible);
        for target in [Whisper, Unvoiced, Voiced, VoicedFricative] {
            assert_eq!(quiet.loss(target), Some(1.));
            assert_eq!(quiet.check(target), Contradicted);
        }
    }
}

#[test]
fn broadband_noise_is_not_evidence_of_a_whispered_vowel() {
    let mut rnd = noise();
    let hiss = measure(|_| rnd()).whole();
    assert_eq!(hiss.check(Voiced), Contradicted);
    assert_eq!(hiss.check(Unvoiced), Compatible);
    assert_eq!(hiss.check(Whisper), Inconclusive);
    let mut last = 0.;
    let shaped = measure(|_| {
        last = last * 0.82 + 0.35 * rnd();
        last
    })
    .whole();
    assert_eq!(shaped.check(Whisper), Compatible);
    assert_eq!(shaped.check(Voiced), Contradicted);
    let mut prior = 0.;
    let mixed = measure(|t| {
        let n = rnd();
        let x = carrier(t) + 0.6 * (n - prior);
        prior = n;
        x
    })
    .whole();
    assert_eq!(mixed.check(VoicedFricative), Compatible, "{mixed:?}");
    assert_eq!(mixed.check(Whisper), Contradicted);
}

#[test]
fn independent_partition_is_bound_and_short_spans_stay_unknown() {
    let rate = 22050;
    let wav = clip(rate, |t| if t < 0.24 { carrier(t) } else { 0. });
    let t = measure_wav(&wav).unwrap();
    assert_eq!(hear_wav(&wav).unwrap().phonation().json(), t.json());
    for (i, f) in t.frames().iter().enumerate() {
        assert_eq!(
            (f.first, f.end),
            (i as u32 * rate / 100, (i as u32 + 4) * rate / 100)
        );
    }
    let analysis = analyze_wav(&wav).unwrap();
    let spans = [(0, 5292, "a"), (5292, 5513, "p"), (5513, 11025, "sil")].map(|(first, end, p)| {
        PhoneSpan {
            first,
            end,
            phone: p.to_owned(),
            concurrent_glide: None,
        }
    });
    let p = BoundPartition::new(
        &analysis,
        t.binding(),
        spans.into(),
        LabelProvenance::CallerBoundUnverified,
    )
    .unwrap();
    assert_eq!(p.estimates(&analysis).unwrap().len(), 3);
    let a = t.partition(&p).unwrap();
    assert_eq!(a[0].voiced, 21);
    assert_eq!(a[1].windows(), 0);
    assert_eq!(a[1].loss(Voiced), None);
    assert_eq!(a[1].check(Quiet), Inconclusive);
    assert_eq!(a[2].quiet, a[2].windows());
    assert_eq!(t.region(0, 882).unwrap().check(Voiced), Inconclusive);
    assert!(t.region(20, 19).is_err());
    assert!(t.region(0, 11026).is_err());
    let mut changed = wav;
    changed[44] ^= 1;
    assert!(p.estimates(&analyze_wav(&changed).unwrap()).is_err());
    assert!(measure_wav(&changed).unwrap().partition(&p).is_err());
}

#[test]
fn channel_risks_survive_downmix() {
    let mut bytes = mono_pcm16_wav(16000, &[32767, -32767].repeat(8000)).unwrap();
    bytes[22..24].copy_from_slice(&2u16.to_le_bytes());
    bytes[28..32].copy_from_slice(&64000u32.to_le_bytes());
    bytes[32..34].copy_from_slice(&4u16.to_le_bytes());
    let t = measure_wav(&bytes).unwrap();
    assert!(t.downmix_cancellation());
    assert_eq!(t.whole().quiet, t.frames().len());
    assert_eq!(t.full_scale_samples(), 16000);
    assert_eq!(t.json(), hear_wav(&bytes).unwrap().phonation().json());
}
