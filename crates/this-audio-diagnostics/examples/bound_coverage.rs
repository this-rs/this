//! Audit short-event coverage without changing diagnostic reports.
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    error::Error,
    fs,
};
use this_audio_diagnostics::{
    Analysis, BoundPartition, LabelProvenance, PhoneSpan, analyze_wav,
    auditory::{EarEstimate, hear_wav},
    compare_partitions,
};
type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct Clip {
    analysis: Analysis,
    labels: BoundPartition,
    phones: Vec<EarEstimate>,
}

fn read(wav: &str, tsv: &str) -> Result<Clip> {
    let bytes = fs::read(wav)?;
    let analysis = analyze_wav(&bytes)?;
    let ear = hear_wav(&bytes)?;
    let text = fs::read_to_string(tsv)?;
    let mut lines = text.lines();
    let binding = analysis.binding();
    let hash: String = binding
        .pcm_sha256
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect();
    let expected = format!("pcmSha256\t{hash}\t{}\t{}", binding.rate, binding.samples);
    if lines.next() != Some(&expected)
        || lines.next() != Some("start_sample\tend_sample\tphone\tconcurrent_glide")
    {
        return Err("unbound labels or unexpected header".into());
    }
    let mut spans = Vec::new();
    for row in lines {
        let mut cols = row.split('\t');
        let first = cols.next().ok_or("start")?.parse()?;
        let end = cols.next().ok_or("end")?.parse()?;
        let phone = cols.next().ok_or("phone")?.to_owned();
        let glide = cols.next().ok_or("concurrent glide column")?;
        if cols.next().is_some()
            || spans.len() >= 8192
            || phone.chars().chain(glide.chars()).any(char::is_control)
        {
            return Err("unexpected span".into());
        }
        spans.push(PhoneSpan {
            first,
            end,
            phone,
            concurrent_glide: (!glide.is_empty()).then(|| glide.to_owned()),
        });
    }
    let labels = BoundPartition::new(
        &analysis,
        binding,
        spans,
        LabelProvenance::CallerBoundUnverified,
    )?;
    let phones = ear.partition(&labels)?;
    eprintln!("{}\t{}", wav, expected);
    Ok(Clip {
        analysis,
        labels,
        phones,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Support {
    NoCompleteFrame,
    NoFrameEnergy,
    Supported,
}
fn support(e: &EarEstimate) -> Support {
    if e.usable_frames == 0 {
        Support::NoCompleteFrame
    } else if e.masked_fraction.is_none() {
        // The receiver's exact nonnegative linear sum was zero. This does
        // not assert that every sample in the labelled interval was silent.
        Support::NoFrameEnergy
    } else {
        Support::Supported
    }
}
#[derive(Clone, Debug)]
struct Pair {
    i: usize,
    j: usize,
    phone: String,
    glide: Option<String>,
    a: Support,
    b: Support,
    frames_a: usize,
    frames_b: usize,
    frames40_a: usize,
    frames40_b: usize,
    shape: Option<f64>,
    upper_hz: f64,
}
impl Pair {
    fn key(&self) -> (usize, usize, &str, Option<&str>) {
        (self.i, self.j, &self.phone, self.glide.as_deref())
    }
    fn shape_reason(&self) -> &'static str {
        if self.shape.is_some() {
            "measured"
        } else if self.a != Support::Supported || self.b != Support::Supported {
            "coverage_or_energy"
        } else {
            // Different rates can exclude both final partial bands. Even
            // with positive total energy, common full bands may be empty.
            "no_shared_band_energy"
        }
    }
}
struct Alignment {
    pairs: Vec<Pair>,
    count_a: usize,
    count_b: usize,
}
fn pairs(a: &Clip, b: &Clip) -> Result<Alignment> {
    let aligned = compare_partitions(&a.analysis, &b.analysis, &a.labels, &b.labels)?;
    assert!(!aligned.accepted_for_calibration);
    let count_a = aligned.count_a;
    let count_b = aligned.count_b;
    let mut pairs = Vec::new();
    for row in aligned.pairs {
        let (i, j) = (row.span_index_a, row.span_index_b);
        let (p, q) = (&a.phones[i], &b.phones[j]);
        let contrast = p.contrast(q);
        let sa = &a.labels.spans()[i];
        let sb = &b.labels.spans()[j];
        assert_eq!(
            (&sa.phone, &sa.concurrent_glide),
            (&sb.phone, &sb.concurrent_glide)
        );
        pairs.push(Pair {
            i,
            j,
            phone: sa.phone.clone(),
            glide: sa.concurrent_glide.clone(),
            a: support(p),
            b: support(q),
            frames_a: p.usable_frames,
            frames_b: q.usable_frames,
            frames40_a: row.a.usable_frames,
            frames40_b: row.b.usable_frames,
            shape: contrast.shape_distance,
            upper_hz: contrast.upper_hz,
        });
    }
    Ok(Alignment {
        pairs,
        count_a,
        count_b,
    })
}

fn opt(v: Option<f64>) -> String {
    v.map_or_else(String::new, |x| format!("{x:.9}"))
}
fn span_rows(clip: &Clip, name: &str, matched: &BTreeSet<usize>) {
    let rate = clip.analysis.binding().rate;
    let width = rate / 50;
    let hop = rate / 200;
    for (i, (p, label)) in clip.phones.iter().zip(clip.labels.spans()).enumerate() {
        let membership = if label.phone == "sil" {
            "sil_excluded_by_matcher"
        } else if matched.contains(&i) {
            "matched"
        } else {
            "unmatched_label"
        };
        println!(
            "span\t{name}\t{i}\t{}\t{}\t{membership}\t{rate}\t{width}\t{hop}\t{}\t{}\t{}\t{}\t{}\t{:?}\t{:.9}\t{}\t{}\t{:.9}\t{}",
            label.phone,
            label.concurrent_glide.as_deref().unwrap_or_default(),
            p.first,
            p.end,
            p.end - p.first,
            p.first % hop,
            p.usable_frames,
            support(p),
            p.rms_dbfs,
            p.rms_dbfs <= -200.,
            opt(p.onset_step),
            p.max_step,
            p.max_step_sample
                .map(|x| (x - p.first).to_string())
                .unwrap_or_default()
        );
    }
}
fn pair_rows(name: &str, alignment: &Alignment, a: &Clip, b: &Clip) {
    println!(
        "alignment\t{name}\t{}\t{}\t{}",
        alignment.count_a,
        alignment.count_b,
        alignment.pairs.len()
    );
    let mut seen_a = BTreeSet::new();
    let mut seen_b = BTreeSet::new();
    for p in &alignment.pairs {
        seen_a.insert(p.i);
        seen_b.insert(p.j);
        println!(
            "pair\t{name}\t{}\t{}\t{}\t{}\t{:?}\t{:?}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            p.i,
            p.j,
            p.phone,
            p.glide.as_deref().unwrap_or_default(),
            p.a,
            p.b,
            p.frames_a,
            p.frames_b,
            p.frames40_a,
            p.frames40_b,
            p.upper_hz,
            opt(p.shape),
            p.shape_reason()
        );
    }
    span_rows(a, &format!("{name}:reference"), &seen_a);
    span_rows(b, &format!("{name}:candidate"), &seen_b);
}
fn comparison_rows(old: &Alignment, new: &Alignment, old_rate: u32, new_rate: u32) -> [usize; 5] {
    let a: BTreeMap<_, _> = old.pairs.iter().map(|p| (p.key(), p)).collect();
    let b: BTreeMap<_, _> = new.pairs.iter().map(|p| (p.key(), p)).collect();
    let keys: BTreeSet<_> = a.keys().chain(b.keys()).copied().collect();
    let (mut common, mut changed, mut only_one, mut stable, mut changed_domain) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    for key in keys {
        let x = a.get(&key);
        let y = b.get(&key);
        let membership = match (x, y) {
            (Some(x), Some(y)) if x.shape.is_some() && y.shape.is_some() => {
                common += 1;
                // Same supported pair still need not mean same numerical
                // domain. Report changed frame count/rate/shared extent.
                if x.frames_a == y.frames_a
                    && x.frames_b == y.frames_b
                    && old_rate == new_rate
                    && x.upper_hz == y.upper_hz
                {
                    stable += 1;
                    "common_supported_same_counts_rate_extent"
                } else {
                    changed_domain += 1;
                    "common_supported_changed_counts_rate_or_extent"
                }
            }
            (Some(x), Some(y))
                if x.shape.is_some() != y.shape.is_some() || x.a != y.a || x.b != y.b =>
            {
                changed += 1;
                "changed_support"
            }
            (Some(_), Some(_)) => "both_unavailable",
            _ => {
                only_one += 1;
                "changed_alignment"
            }
        };
        println!(
            "comparison\t{}\t{}\t{}\t{}\t{membership}\t{}\t{}\t{}\t{}",
            key.0,
            key.1,
            key.2,
            key.3.unwrap_or_default(),
            opt(x.and_then(|p| p.shape)),
            opt(y.and_then(|p| p.shape)),
            x.map(|p| p.frames_b.to_string()).unwrap_or_default(),
            y.map(|p| p.frames_b.to_string()).unwrap_or_default()
        );
    }
    // No mean, score, or claim of improved quality is computed. Equal
    // supported labels alone also cannot establish forced alignment.
    println!("intersection\t{common}\t{stable}\t{changed_domain}\t{changed}\t{only_one}");
    [common, stable, changed_domain, changed, only_one]
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [ra, rt, ba, bt, ca, ct] = &args[..] else {
        return Err("expected reference.wav reference.tsv baseline.wav baseline.tsv candidate.wav candidate.tsv".into());
    };
    let reference = read(ra, rt)?;
    let baseline = read(ba, bt)?;
    let candidate = read(ca, ct)?;
    let old = pairs(&reference, &baseline)?;
    let new = pairs(&reference, &candidate)?;
    println!(
        "scope\tdigital_downmix_coverage_only\tlabels_unverified\tno_calibration_or_quality_score"
    );
    println!("header:alignment\tcomparison\tnon_sil_reference\tnon_sil_candidate\tmatched_pairs");
    println!(
        "header:span\tcomparison_side\tindex\tphone\tglide\tlabel_membership\trate\twidth\thop\tfirst\tend\tlength_samples\tfirst_mod_hop\tframes20\tsupport\trms_dbfs\trms_at_display_floor\tonset_step\tmax_step\tmax_step_relative_sample"
    );
    println!(
        "header:pair\tcomparison\tspan_reference\tspan_candidate\tphone\tglide\tsupport_reference\tsupport_candidate\tframes20_reference\tframes20_candidate\tframes40_reference\tframes40_candidate\tupper_hz\tshape\tshape_reason"
    );
    println!(
        "header:comparison\tspan_reference\tspan_candidate\tphone\tglide\tintersection_membership\tbaseline_shape\tcandidate_shape\tbaseline_frames20\tcandidate_frames20"
    );
    println!(
        "header:intersection\tcommon_supported\tcommon_same_counts_rate_extent\tcommon_changed_counts_rate_or_extent\tchanged_support\tchanged_alignment"
    );
    pair_rows("baseline", &old, &reference, &baseline);
    pair_rows("candidate", &new, &reference, &candidate);
    let _ = comparison_rows(
        &old,
        &new,
        baseline.analysis.binding().rate,
        candidate.analysis.binding().rate,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const RATE: u32 = 22050;
    const N: usize = 3300;
    fn wav(samples: &[i16]) -> Vec<u8> {
        let n = samples.len() as u32;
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
        for v in samples {
            b.extend(v.to_le_bytes());
        }
        b
    }
    fn fixture(shift: u32) -> Clip {
        let mut x = [0i16; N];
        let mut spans = Vec::new();
        let mut last = 0;
        // Exact 441-sample short transient, unaligned audible transient
        // outside its only complete frame, >=25ms control, true-zero span.
        for (i, (first, length, label)) in [
            (440, 441, "p"),
            (991, 551, "b"),
            (1650, 552, "a"),
            (2420, 552, "z"),
        ]
        .into_iter()
        .enumerate()
        {
            let first = first + shift;
            let end = first + length;
            spans.push(PhoneSpan {
                first: last,
                end: first,
                phone: "sil".into(),
                concurrent_glide: None,
            });
            spans.push(PhoneSpan {
                first,
                end,
                phone: label.into(),
                concurrent_glide: None,
            });
            last = end;
            match i {
                0 => {
                    // identical two sample steps at same relative indices
                    x[(first + 100) as usize] = 8192;
                    x[(first + 101) as usize] = -4096;
                }
                1 => {
                    // audible sample outside every complete global frame
                    x[(first + 10) as usize] = 8192;
                }
                2 => {
                    for (n, v) in x[first as usize..end as usize].iter_mut().enumerate() {
                        *v = if n % 2 == 0 { 4096 } else { -4096 };
                    }
                }
                _ => assert!(x[first as usize..end as usize].iter().all(|&v| v == 0)),
            }
        }
        spans.push(PhoneSpan {
            first: last,
            end: N as u32,
            phone: "sil".into(),
            concurrent_glide: None,
        });
        let bytes = wav(&x);
        let analysis = analyze_wav(&bytes).unwrap();
        let ear = hear_wav(&bytes).unwrap();
        let labels = BoundPartition::new(
            &analysis,
            analysis.binding(),
            spans,
            LabelProvenance::CallerBoundUnverified,
        )
        .unwrap();
        let phones = ear.partition(&labels).unwrap();
        for (p, s) in phones.iter().zip(labels.spans()) {
            let direct = ear.region(s.first, s.end).unwrap();
            assert_eq!(direct.usable_frames, p.usable_frames);
            assert_eq!(direct.rms_dbfs, p.rms_dbfs);
            let samples = &x[s.first as usize..s.end as usize];
            let rms = (samples
                .iter()
                .map(|&v| (f64::from(v) / 32768.).powi(2))
                .sum::<f64>()
                / samples.len() as f64)
                .sqrt();
            assert!((p.rms_dbfs - 20. * rms.max(1e-10).log10()).abs() < 1e-12);
            let steps = samples
                .windows(2)
                .map(|w| (f64::from(w[1]) - f64::from(w[0])).abs() / 32768.);
            assert_eq!(p.max_step, steps.fold(0., f64::max));
            // Independent enumerator: no shared ceil/floor formula.
            let expected = (0..=N as u32 - 441)
                .step_by(110)
                .filter(|&start| start >= s.first && start + 441 <= s.end)
                .count();
            assert_eq!(p.usable_frames, expected);
        }
        Clip {
            analysis,
            labels,
            phones,
        }
    }
    #[test]
    fn one_sample_changes_coverage_not_transient() {
        let reference = fixture(0);
        let baseline = fixture(0);
        let shifted = fixture(1);
        let old = pairs(&reference, &baseline).unwrap();
        let new = pairs(&reference, &shifted).unwrap();
        assert_eq!((old.count_a, old.count_b, old.pairs.len()), (4, 4, 4));
        assert_eq!((new.count_a, new.count_b, new.pairs.len()), (4, 4, 4));
        let p = &reference.phones[1];
        let q = &shifted.phones[1];
        assert_eq!((p.usable_frames, q.usable_frames), (1, 0));
        assert_eq!(p.rms_dbfs, q.rms_dbfs);
        assert!(p.rms_dbfs > -200.);
        assert_eq!(p.max_step, q.max_step);
        assert_eq!(
            p.max_step_sample.map(|k| k - p.first),
            q.max_step_sample.map(|k| k - q.first)
        );
        assert_eq!(p.onset_step, q.onset_step);
        assert_eq!(support(p), Support::Supported);
        assert_eq!(support(q), Support::NoCompleteFrame);
        assert_eq!(old.pairs[0].shape, Some(0.));
        assert_eq!(new.pairs[0].shape, None);
        assert_eq!((new.pairs[0].frames40_a, new.pairs[0].frames40_b), (0, 0));
        for clip in [&reference, &shifted] {
            let uncovered = &clip.phones[3];
            let long = &clip.phones[5];
            let zero = &clip.phones[7];
            assert_eq!(support(uncovered), Support::NoFrameEnergy);
            assert!(
                uncovered.usable_frames > 0
                    && uncovered.rms_dbfs > -200.
                    && uncovered.max_step > 0.
            );
            assert!(long.end - long.first >= 552 && long.usable_frames > 0);
            assert_eq!(support(long), Support::Supported);
            assert_eq!(support(zero), Support::NoFrameEnergy);
            assert!(zero.usable_frames > 0);
            assert!((zero.rms_dbfs + 200.).abs() < 1e-12);
            assert_eq!(zero.max_step, 0.);
        }
        assert_eq!(old.pairs.iter().filter(|p| p.shape.is_some()).count(), 2);
        assert_eq!(new.pairs.iter().filter(|p| p.shape.is_some()).count(), 1);
        assert!(old.pairs[2].shape.is_some() && new.pairs[2].shape.is_some());
        assert_eq!(comparison_rows(&old, &new, RATE, RATE), [1, 0, 1, 1, 0]);
        // True zero and audible-outside-frame are distinct in sample domain,
        // despite the same NoFrameEnergy spectral reason.
        assert_ne!(reference.phones[3].rms_dbfs, reference.phones[7].rms_dbfs);
        assert_ne!(reference.phones[3].max_step, reference.phones[7].max_step);
    }

    #[test]
    fn changed_labels_and_bad_binding_stay_separate() {
        let reference = fixture(0);
        let baseline = fixture(0);
        let mut candidate = fixture(1);
        let normal = pairs(&reference, &baseline).unwrap();
        let mut spans = candidate.labels.spans().to_vec();
        // Same intervals, but a different labelling; no invented match.
        spans[3].phone = "x".into();
        assert!(
            BoundPartition::new(
                &candidate.analysis,
                reference.analysis.binding(),
                spans.clone(),
                LabelProvenance::CallerBoundUnverified
            )
            .is_err()
        );
        let mut invalid = spans.clone();
        invalid[1].first += 1;
        assert!(
            BoundPartition::new(
                &candidate.analysis,
                candidate.analysis.binding(),
                invalid,
                LabelProvenance::CallerBoundUnverified
            )
            .is_err()
        );
        candidate.labels = BoundPartition::new(
            &candidate.analysis,
            candidate.analysis.binding(),
            spans,
            LabelProvenance::CallerBoundUnverified,
        )
        .unwrap();
        let changed = pairs(&reference, &candidate).unwrap();
        assert_eq!(
            (changed.count_a, changed.count_b, changed.pairs.len()),
            (4, 4, 3)
        );
        assert_eq!(
            comparison_rows(&normal, &changed, RATE, RATE),
            [1, 0, 1, 1, 1]
        );
    }
}
