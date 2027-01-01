use std::{error::Error, fs};
use this_audio_diagnostics::{
    Analysis, BoundPartition, LabelProvenance, PhoneSpan, analyze_wav,
    auditory::{Auditory, hear_wav},
};
type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub fn hash(ear: &Auditory) -> String {
    ear.binding()
        .pcm_sha256
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

pub fn read(wav: &str, tsv: &str) -> Result<(Analysis, Auditory, BoundPartition)> {
    let bytes = fs::read(wav)?;
    let analysis = analyze_wav(&bytes)?;
    let ear = hear_wav(&bytes)?;
    let text = fs::read_to_string(tsv)?;
    let mut lines = text.lines();
    let binding = analysis.binding();
    let hash = hash(&ear);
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
    Ok((analysis, ear, labels))
}

pub fn opt(v: Option<f64>) -> String {
    v.map_or_else(String::new, |x| format!("{x:.6}"))
}
