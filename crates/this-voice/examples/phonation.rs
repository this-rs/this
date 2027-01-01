//! Compare a caller's French schedule with independently measured PCM.
//! Printed findings are local acoustic checks, never speaker judgements.
use std::{env, fs};
use this_audio_diagnostics::{
    BoundPartition, LabelProvenance, PhoneSpan, analyze_wav, auditory::phonation::measure_wav,
};
use this_voice::radiation::phonation_target;

fn parse_schedule(tsv: &str) -> Result<Vec<PhoneSpan>, &'static str> {
    let mut lines = tsv.lines();
    if lines.next() != Some("start_sample\tend_sample\tphone\tstress") {
        return Err("expected a sample-domain schedule");
    }
    lines
        .map(|line| {
            let mut fields = line.split('\t');
            let first = fields.next().and_then(|s| s.parse().ok()).ok_or("start")?;
            let end = fields.next().and_then(|s| s.parse().ok()).ok_or("end")?;
            let phone = fields.next().ok_or("phone")?;
            if fields.next().is_none()
                || fields.next().is_some()
                || phone.chars().any(char::is_control)
            {
                return Err("invalid schedule row");
            }
            Ok(PhoneSpan {
                first,
                end,
                phone: phone.to_owned(),
                concurrent_glide: None,
            })
        })
        .collect()
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if !(args.len() == 3 || args.len() == 4 && args[3] == "--whisper") {
        return Err("expected clip.wav schedule.tsv WAV_SHA256 [--whisper]".into());
    }
    let bytes = fs::read(&args[0])?;
    let track = measure_wav(&bytes)?;
    let hash: String = track
        .binding()
        .wav_sha256
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if args[2].to_str() != Some(&hash) {
        return Err("wrong WAV SHA-256".into());
    }
    let analysis = analyze_wav(&bytes)?;
    let partition = BoundPartition::new(
        &analysis,
        track.binding(),
        parse_schedule(&fs::read_to_string(&args[1])?)?,
        LabelProvenance::CallerBoundUnverified,
    )?;
    println!(
        "wav_sha256\tfirst\tend\tphone\ttarget\tfinding\twindows\tquiet\ttonal\tvoiced\tmixed\taperiodic\tshaped_noise\tuncertain\tmedian_f0_hz\tf1_candidate\tf2_candidate\tf3_candidate\trms_dbfs"
    );
    for ((s, m), segment) in partition
        .spans()
        .iter()
        .zip(track.partition(&partition)?)
        .zip(partition.estimates(&analysis)?)
    {
        let target = phonation_target(&s.phone, args.len() == 4);
        let (goal, finding) = target.map_or_else(
            || ("-".to_owned(), "-".to_owned()),
            |t| (format!("{t:?}"), format!("{:?}", m.check(t))),
        );
        let show = |v: Option<f64>| v.map(|x| format!("{x:.3}")).unwrap_or_default();
        let hz = show(m.median_f0_hz);
        let [f1, f2, f3] = segment.formants_hz_candidate.map(show);
        let rms = show(segment.rms_dbfs);
        println!(
            "{hash}\t{}\t{}\t{}\t{goal}\t{finding}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{hz}\t{f1}\t{f2}\t{f3}\t{rms}",
            s.first,
            s.end,
            s.phone,
            m.windows(),
            m.quiet,
            m.tonal,
            m.voiced,
            m.mixed,
            m.aperiodic,
            m.shaped_noise,
            m.uncertain
        );
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_accept_sample_domain_rows() {
        let header = "start_sample\tend_sample\tphone\tstress\n";
        for bad in [
            "0.0\t1\ts\t0",
            "0\t1\ts",
            "0\t1\ts\t0\textra",
            "0\t1\t\rs\t0",
        ] {
            assert!(parse_schedule(&format!("{header}{bad}")).is_err());
        }
        let rows = parse_schedule(&format!("{header}0\t6000\tɛ̃\t1\n")).unwrap();
        assert_eq!(rows[0].phone, "ɛ̃");
    }
}
