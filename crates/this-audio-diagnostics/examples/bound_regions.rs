//! Compare two caller-bound phone timelines in the same alphabet.
mod common;
use common::opt;
use std::{env, error::Error};
use this_audio_diagnostics::{
    Analysis, BoundPartition, SegmentEstimate,
    auditory::{Auditory, EarEstimate, PeriodEstimate},
    compare_partitions,
};
type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct Clip {
    analysis: Analysis,
    labels: BoundPartition,
    ear: Auditory,
    phones: Vec<EarEstimate>,
    periods: Vec<PeriodEstimate>,
}

fn read(wav: &str, tsv: &str) -> Result<Clip> {
    let (analysis, ear, labels) = common::read(wav, tsv)?;
    let phones = ear.partition(&labels)?;
    let periods = ear.periods(&analysis)?;
    let binding = ear.binding();
    eprintln!(
        "{wav}\tpcmSha256\t{}\t{}\t{}\t{} candidate periods",
        common::hash(&ear),
        binding.rate,
        binding.samples,
        periods.len()
    );
    Ok(Clip {
        analysis,
        labels,
        ear,
        phones,
        periods,
    })
}

fn report(p: &EarEstimate, s: &SegmentEstimate, periods: &[PeriodEstimate]) -> String {
    let mut count = 0;
    let mut sum = 0.;
    for pair in periods {
        if pair.first >= p.first && pair.first + pair.lag * 2 <= p.end {
            count += 1;
            sum += pair.relative_residual;
        }
    }
    let mean_residual = if count == 0 {
        None
    } else {
        Some(sum / count as f64)
    };
    let [f1, f2, f3] = s.formants_hz_candidate;
    format!(
        "{}\t{}\t{:.4}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.8}\t{}\t{}\t{}\t{}\t{count}\t{}\t{}",
        p.first,
        p.end,
        p.rms_dbfs,
        opt(s.f0_hz_candidate),
        opt(f1),
        opt(f2),
        opt(f3),
        opt(p.masked_fraction),
        opt(p.onset_step),
        p.max_step,
        p.max_step_sample.map(|x| x.to_string()).unwrap_or_default(),
        p.usable_frames,
        s.usable_frames,
        opt(s.periodic_fraction),
        opt(mean_residual),
        s.flags.join(" | ")
    )
}

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let [wav_a, tsv_a, wav_b, tsv_b] = &args[..] else {
        return Err("expected a.wav a.tsv b.wav b.tsv".into());
    };
    let a = read(wav_a, tsv_a)?;
    let b = read(wav_b, tsv_b)?;
    let alignment = compare_partitions(&a.analysis, &b.analysis, &a.labels, &b.labels)?;
    eprintln!(
        "Unverified candidate alignment: {} pairs / {} and {} non-silence spans",
        alignment.pairs.len(),
        alignment.count_a,
        alignment.count_b
    );
    print!("span_a\tspan_b\tphone\tconcurrent_glide");
    for id in ["a", "b"] {
        for field in [
            "first",
            "end",
            "rms_dbfs",
            "f0",
            "f1",
            "f2",
            "f3",
            "masked_fraction",
            "onset_step",
            "max_step",
            "max_step_sample",
            "frames20",
            "frames40",
            "periodic_fraction",
            "period_pairs",
            "mean_period_residual",
            "flags",
        ] {
            print!("\t{field}_{id}");
        }
    }
    println!("\tdelta_duration_s\tdelta_rms_db\tupper_hz\tphone_shape\tprevious_plus_phone_shape");
    let mut previous = None;
    for pair in alignment.pairs {
        let (i, j) = (pair.span_index_a, pair.span_index_b);
        let (p, q) = (&a.phones[i], &b.phones[j]);
        let contrast = p.contrast(q);
        let diphone = if previous == Some((i, j)) {
            a.ear
                .region(a.phones[i - 1].first, p.end)?
                .contrast(&b.ear.region(b.phones[j - 1].first, q.end)?)
                .shape_distance
        } else {
            None
        };
        previous = Some((i + 1, j + 1));
        println!(
            "{i}\t{j}\t{}\t{}\t{}\t{}\t{:.6}\t{:.4}\t{}\t{}\t{}",
            a.labels.spans()[i].phone,
            a.labels.spans()[i]
                .concurrent_glide
                .as_deref()
                .unwrap_or_default(),
            report(p, &pair.a, &a.periods),
            report(q, &pair.b, &b.periods),
            contrast.duration_delta_seconds,
            contrast.rms_delta_db,
            contrast.upper_hz,
            opt(contrast.shape_distance),
            opt(diphone)
        );
    }
    Ok(())
}
