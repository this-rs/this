//! Measure a series of caller-bound WAVs without using the target phone
//! in the acoustic extraction. CSV vectors inside TSV columns have 12 entries.
mod common;
use common::opt;
use std::{env, error::Error};
use this_audio_diagnostics::auditory::articulation::Nucleus;

fn shape(nucleus: Option<&Nucleus>) -> String {
    nucleus
        .map(|n| {
            n.fractions()
                .iter()
                .map(f64::to_string)
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default()
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let (clips, extra) = args.as_chunks::<2>();
    if clips.is_empty() || !extra.is_empty() {
        return Err("expected one or more pairs: clip.wav labels.tsv".into());
    }
    println!(
        "clip\tpcm_sha256\trate\tspan\tfirst\tend\tphone\tconcurrent_glide\tlate_excess\tpeak_step_sample\ttransition_distance\tentry\tnucleus\texit"
    );
    for (clip, [wav, tsv]) in clips.iter().enumerate() {
        let (_, ear, labels) = common::read(wav, tsv)?;
        let binding = ear.binding();
        let hash = common::hash(&ear);
        for (span, (s, m)) in labels
            .spans()
            .iter()
            .zip(ear.articulation(&labels)?)
            .enumerate()
        {
            let tr = m.transition.as_ref();
            println!(
                "{clip}\t{hash}\t{}\t{span}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                binding.rate,
                s.first,
                s.end,
                s.phone,
                s.concurrent_glide.as_deref().unwrap_or_default(),
                opt(m.release.as_ref().map(|x| x.late_excess)),
                m.release
                    .map(|x| x.peak_step_sample.to_string())
                    .unwrap_or_default(),
                opt(tr.map(|[a, b]| a.distance(b))),
                shape(tr.map(|t| &t[0])),
                shape(m.nucleus.as_ref()),
                shape(tr.map(|t| &t[1])),
            );
        }
    }
    Ok(())
}
