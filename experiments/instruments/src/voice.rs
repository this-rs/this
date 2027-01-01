//! Numeric PCM witnesses, separate from the semantics of annotated turns.
//! No speech recordings, synthesized speaker, playback or external action.
use super::{Check, Fixture, Kind, Suite};
use serde::Deserialize;
use serde_json::{Value, json};
#[cfg(test)]
use this_audio_diagnostics::{
    Analysis, BoundPartition, LabelProvenance, PhoneSpan, compare_partitions, hypotheses,
};
use this_audio_diagnostics::{analyze_wav, auditory::hear_wav};

const RATE: u32 = 8_000;
const HALF: u32 = 800;

// PCM16 triangle on the exact sample grid. A period of 40 samples has
// squared sum 2*100 + 4*(1² + ... + 9²) = 1340 before scaling.
fn signal(change: usize, gain: i16, next: i16) -> Vec<i16> {
    (0..1600)
        .map(|i| {
            let (step, scale) = if i < change { (1, gain) } else { (2, next) };
            let v = ((i * step % 40) as i16 - 20).abs() - 10;
            v * scale
        })
        .collect()
}

fn wav(pcm: &[i16]) -> Vec<u8> {
    let n = 2 * HALF;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + 2 * n).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(RATE.to_le_bytes());
    b.extend((2 * RATE).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend((2 * n).to_le_bytes());
    for sample in pcm {
        b.extend(sample.to_le_bytes());
    }
    b
}

#[cfg(test)]
fn labels(a: &Analysis) -> Result<BoundPartition, &'static str> {
    let span = |first, end, phone: &str| PhoneSpan {
        first,
        end,
        phone: phone.into(),
        concurrent_glide: None,
    };
    BoundPartition::new(
        a,
        a.binding(),
        vec![span(0, HALF, "token-A"), span(HALF, 2 * HALF, "token-B")],
        LabelProvenance::CallerBoundUnverified,
    )
}

// A receiver with a fixed noise gate. Decode each 20 ms frame by counting
// zero crossings, independently of the FFT. No recognition of natural speech.
fn reception(pcm: &[i16]) -> (i64, i64) {
    let mut missed = 0;
    let mut errors = 0;
    for (slot, word) in pcm.chunks(800).enumerate() {
        let hits = word
            .chunks(160)
            .filter(|frame| {
                frame.iter().any(|s| s.unsigned_abs() >= 6000)
                    && frame.windows(2).filter(|p| p[0] < 0 && p[1] >= 0).count() == 4 << slot
            })
            .count();
        errors += 5 - hits as i64;
        missed += i64::from(hits < 3);
    }
    (missed, errors)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trace {
    source: Vec<i16>,
    received: Vec<i16>,
    turn: String,
    act: String,
    referent: Option<usize>,
    after: [String; 2],
}

// The speaker has two beacons, red and green, initially at base.
// Check the observed state independently of the *claimed* action or target.
fn semantics(t: &Trace) -> Result<[i64; 3], String> {
    let (request, repair) = t
        .turn
        .split_once(" / ")
        .map_or((t.turn.as_str(), None), |(a, b)| (a, Some(b)));
    let fields: Vec<_> = request.split_whitespace().collect();
    let [
        "porte" | "déplace",
        "la",
        "balise",
        qualifiers @ ..,
        "au",
        destination,
    ] = fields.as_slice()
    else {
        return Err("unsupported request".into());
    };
    if !matches!(qualifiers, [] | ["verte"] | ["rouge"])
        || !matches!(*destination, "quai" | "phare")
    {
        return Err("unknown goal".into());
    }
    let qualifier = match repair {
        Some(text) => &[text
            .strip_prefix("non la ")
            .ok_or("unsupported correction")?][..],
        None => qualifiers,
    };
    let target = match qualifier {
        [] => None,
        ["rouge"] => Some(0),
        ["verte"] => Some(1),
        _ => return Err("unknown referent".into()),
    };
    let mut goal = ["base"; 2];
    let expected_act = if let Some(i) = target {
        goal[i] = destination;
        "move"
    } else {
        "clarify"
    };
    Ok([
        i64::from(t.act != expected_act),
        i64::from(t.referent != target),
        i64::from(t.after != goal),
    ])
}

fn measure(input: &Value, index: usize) -> Result<i64, String> {
    let t: Trace = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;
    if t.source.len() != 1600 || t.received.len() != 1600 {
        return Err("stem clock".into());
    }
    match index {
        0 => Ok(reception(&t.source).0),
        1 => Ok(t
            .source
            .chunks(160)
            .zip(t.received.chunks(160))
            .filter(|(a, b)| a != b)
            .count() as i64),
        2 => {
            let bytes = wav(&t.received);
            let ear = hear_wav(&bytes)?;
            Ok((ear.summary().rms_dbfs * 1000.).round() as i64)
        }
        3 => {
            let analysis = analyze_wav(&wav(&t.received))?;
            let spec = analysis
                .spectrograms()
                .iter()
                .find(|s| s.window_ms == 32)
                .ok_or("missing FFT")?;
            // At 8 kHz, the nearest 256-point centers are 187.5 Hz and
            // 406.25 Hz, represented in display bands 7 and 16.
            let mut misses = 0;
            for (i, expected) in [(1, 7), (9, 16)] {
                let frame = spec.frames.get(i).ok_or("incomplete FFT")?;
                let peak = frame
                    .iter()
                    .enumerate()
                    .filter(|(j, db)| spec.band_bin_counts[*j] > 0 && **db > -100.)
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .map(|(j, _)| j);
                misses += i64::from(peak != Some(expected));
            }
            Ok(misses)
        }
        4 => Ok(reception(&t.received).1),
        5 => Ok(reception(&t.received).0),
        6..=8 => Ok(semantics(&t)?[index - 6]),
        _ => Err("unknown voice operator".into()),
    }
}

pub fn limits() -> Vec<(i64, i64)> {
    let mut intervals = vec![(0, 0); 9];
    intervals[2] = (-14900, -14700);
    intervals
}

pub fn suite() -> Suite {
    use Kind::{Estimated, Measured};
    let check = |id, unit, operator, kind, uncertainty| Check {
        id,
        unit,
        operator,
        kind,
        cost: 1,
        uncertainty,
    };
    let checks = vec![
        check(
            "source",
            "tokens",
            "zero-crossing votes on sender",
            Measured,
            0,
        ),
        check("path", "frames", "synchronized PCM inequality", Measured, 0),
        check("level", "mdBFS", "auditory RMS", Measured, 1),
        check("spectrum", "slots", "32 ms FFT peak mismatch", Measured, 0),
        check(
            "articulation",
            "frames",
            "symbol timing mismatch proxy",
            Estimated,
            0,
        ),
        check(
            "intelligibility",
            "tokens",
            "finite receiver errors",
            Measured,
            0,
        ),
        check("act", "mismatch", "action vs ambiguity", Measured, 0),
        check(
            "reference",
            "mismatch",
            "target after correction",
            Measured,
            0,
        ),
        check(
            "objective",
            "mismatch",
            "post-state vs independent goal",
            Measured,
            0,
        ),
    ];
    let clean = signal(800, 1024, 1024);
    let substitution = signal(1600, 1024, 1024);
    let base = ["base", "base"];
    let left = ["quai", "base"];
    let right = ["base", "phare"];
    let fixture = |name,
                   source: &[i16],
                   received: &[i16],
                   (turn, act, referent, after): (&str, &str, Option<usize>, [&str; 2]),
                   expected| Fixture {
        name,
        input: json!({"source":source,"received":received,"turn":turn,"act":act,"referent":referent,"after":after}),
        expected,
    };
    // Blind scoring labels. RMS uses 33.5 and 34 units² per sample
    // for the two periods. Gate and decoder are specified before the run.
    let fixtures = vec![
        fixture(
            "control",
            &clean,
            &clean,
            ("porte la balise rouge au quai", "move", Some(0), left),
            vec![0, 0, -14820, 0, 0, 0, 0, 0, 0],
        ),
        fixture(
            "sender substitution",
            &substitution,
            &substitution,
            ("déplace la balise au phare", "clarify", None, base),
            vec![1, 0, -14853, 1, 5, 1, 0, 0, 0],
        ),
        fixture(
            "path substitution",
            &clean,
            &substitution,
            (
                "déplace la balise rouge au phare / non la verte",
                "move",
                Some(1),
                right,
            ),
            vec![0, 5, -14853, 1, 5, 1, 0, 0, 0],
        ),
        fixture(
            "attenuation",
            &clean,
            &signal(800, 512, 512),
            ("porte la balise verte au phare", "move", Some(1), right),
            vec![0, 10, -20841, 0, 10, 2, 0, 0, 0],
        ),
        fixture(
            "late boundary",
            &clean,
            &signal(1120, 1024, 1024),
            (
                "porte la balise verte au quai / non la rouge",
                "move",
                Some(0),
                left,
            ),
            vec![0, 2, -14833, 0, 2, 0, 0, 0, 0],
        ),
        fixture(
            "lost slot",
            &clean,
            &signal(800, 1024, 0),
            ("déplace la balise rouge au quai", "move", Some(0), left),
            vec![0, 5, -17863, 1, 5, 1, 0, 0, 0],
        ),
        fixture(
            "premature act",
            &clean,
            &clean,
            ("porte la balise au quai", "move", Some(0), left),
            vec![0, 0, -14820, 0, 0, 0, 1, 1, 1],
        ),
        fixture(
            "ignored correction",
            &clean,
            &clean,
            (
                "porte la balise rouge au phare / non la verte",
                "move",
                Some(0),
                ["phare", "base"],
            ),
            vec![0, 0, -14820, 0, 0, 0, 0, 1, 1],
        ),
        fixture(
            "unmet goal",
            &clean,
            &clean,
            ("déplace la balise verte au phare", "move", Some(1), base),
            vec![0, 0, -14820, 0, 0, 0, 0, 0, 1],
        ),
    ];
    Suite {
        id: "voice",
        validity: "8 kHz paired PCM, two synthetic symbols, controlled French beacon tasks, no human perception",
        checks,
        fixtures,
        measure,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn causal_controls_and_refusals() -> Result<(), String> {
        let s = suite();
        for f in &s.fixtures {
            for (i, expected) in f.expected.iter().enumerate() {
                assert_eq!(measure(&f.input, i)?, *expected, "{} {i}", f.name);
            }
        }
        let a = analyze_wav(&wav(&signal(800, 1024, 1024)))?;
        let bytes = wav(&signal(800, 1024, 0));
        let b = analyze_wav(&bytes)?;
        let ear = hear_wav(&bytes)?;
        let left = labels(&a)?;
        let right = labels(&b)?;
        assert!(ear.partition(&left).is_err());
        let lost = &ear.partition(&right)?[1];
        assert_eq!(lost.masked_fraction, None);
        let pairs = compare_partitions(&a, &b, &left, &right)?;
        assert_eq!(pairs.pairs.len(), 2);
        assert!(!pairs.accepted_for_calibration);
        assert!(hypotheses(&a, &b).iter().all(|h| !h.admitted_as_cause));
        let mut bad = s.fixtures[0].input.clone();
        bad["turn"] = json!("retire tout");
        assert!(measure(&bad, 6).is_err());
        bad["source"] = json!([1]);
        assert!(measure(&bad, 0).is_err());
        Ok(())
    }
}
