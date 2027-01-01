//! Acoustic evidence, computed before consulting any phone or synthesis control.
//! Local voicing is not a certificate of speech, identity or naturalness.
use super::{Auditory, powers};
use crate::{BoundPartition, ClipBinding, db, hex, num, opt, parse, pitch, rms};
use std::fmt::Write;

/// A description of a 40 ms interval, not a phoneme label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Quiet,
    Tonal,
    Voiced,
    Mixed,
    Aperiodic,
    Uncertain,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Tonal => "tonal",
            Self::Voiced => "voiced",
            Self::Mixed => "mixed",
            Self::Aperiodic => "aperiodic",
            Self::Uncertain => "uncertain",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub first: u32,
    pub end: u32,
    pub kind: Kind,
    /// RMS of the mean-subtracted mono interval.
    pub dbfs: f64,
    pub periodicity: f64,
    pub low_periodicity: f64,
    /// Retained only with spectral support for voicing.
    pub f0_hz: Option<f64>,
    /// Fraction of 55–4000 Hz power near multiples of the candidate.
    pub harmonic_share: Option<f64>,
    /// Fraction of all AC power above 3000 Hz, up to this clip's Nyquist.
    pub upper_share: Option<f64>,
    /// Concentration near the strongest single spectral line.
    pub tone_share: Option<f64>,
    /// Largest single 250 Hz band below 4 kHz as a share of all AC power.
    pub band_share: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Source {
    rails: usize,
    cancellation: bool,
}
impl Source {
    pub(super) fn from_wav(w: &crate::Wav) -> Self {
        Self {
            rails: crate::full_scale_samples(&w.interleaved),
            cancellation: w.channels == 2 && rms(&w.mono) < 0.1 * rms(&w.interleaved),
        }
    }
}

pub struct Track {
    source: Source,
    binding: ClipBinding,
    frames: Vec<Frame>,
}

pub fn measure_wav(bytes: &[u8]) -> Result<Track, &'static str> {
    let w = parse(bytes)?;
    Ok(track(w.binding(), &w.mono, Source::from_wav(&w)))
}

impl Auditory {
    /// Reuse the exact downmix already held by this receiver.
    pub fn phonation(&self) -> Track {
        track(self.binding(), &self.mono, self.source)
    }
}

fn track(binding: ClipBinding, x: &[f64], source: Source) -> Track {
    let rate = binding.rate as usize;
    // Use absolute times. A 10 ms hop need not be an integer number of samples.
    let at = |i: usize| (i as u64 * rate as u64 / 100) as usize;
    let frames = (0..)
        .map(|i| (at(i), at(i + 4)))
        .take_while(|&(_, end)| end <= x.len())
        .map(|(a, b)| observe(&x[a..b], rate, a as u32))
        .collect();
    Track {
        binding,
        frames,
        source,
    }
}

// A short box filter before the shared pitch estimator reduces capture
// by frication. Require harmonic evidence from the original full-rate PCM.
fn low_pass(x: &[f64], rate: usize) -> Vec<f64> {
    let width = (rate + 1000) / 2000;
    let mut sum = 0.;
    let mut out = Vec::with_capacity(x.len());
    for (i, &v) in x.iter().enumerate() {
        sum += v;
        if i >= width {
            sum -= x[i - width];
        }
        if i + 1 >= width {
            out.push(sum / width as f64);
        }
    }
    out
}

fn observe(x: &[f64], rate: usize, first: u32) -> Frame {
    let mean = x.iter().sum::<f64>() / x.len() as f64;
    let ac: Vec<_> = x.iter().map(|s| s - mean).collect();
    let mut frame = Frame {
        first,
        end: first + x.len() as u32,
        kind: Kind::Quiet,
        dbfs: db(rms(&ac)),
        periodicity: 0.,
        low_periodicity: 0.,
        f0_hz: None,
        harmonic_share: None,
        upper_share: None,
        tone_share: None,
        band_share: None,
    };
    if frame.dbfs < -72. {
        return frame;
    }
    let (broad, periodicity) = pitch(&ac, rate);
    let (low, lp) = pitch(&low_pass(&ac, rate), rate);
    frame.periodicity = periodicity.clamp(0., 1.);
    frame.low_periodicity = lp.clamp(0., 1.);
    let candidate = low.or(broad).filter(|f| (65. ..=500.).contains(f));
    let n = 2 * ac.len().next_power_of_two();
    let ends: Vec<_> = (1..=n / 2 + 1).collect();
    let bins = powers(&ac, n, &ends);
    let step = rate as f64 / n as f64;
    let total = bins.iter().skip(1).sum::<f64>();
    if total <= 0. {
        frame.kind = Kind::Uncertain;
        return frame;
    }
    let peak = bins
        .iter()
        .enumerate()
        .skip(1)
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap()
        .0;
    let (mut tonal, mut upper, mut support, mut harmonic) = (0., 0., 0., 0.);
    let mut bands = [0.; 16];
    for (k, &p) in bins.iter().enumerate().skip(1) {
        let f = k as f64 * step;
        if k.abs_diff(peak) as f64 * step <= 50. {
            tonal += p;
        }
        if f > 3000. {
            upper += p;
        }
        if (55. ..=4000.).contains(&f) {
            support += p;
            bands[((f / 250.) as usize).min(15)] += p;
            if let Some(f0) = candidate {
                let h = (f / f0).round();
                if h >= 1. && (f - h * f0).abs() <= (0.24 * f0).min(48.) {
                    harmonic += p;
                }
            }
        }
    }
    frame.upper_share = Some(upper / total);
    frame.tone_share = Some(tonal / total);
    frame.band_share = Some(bands.into_iter().fold(0., f64::max) / total);
    if candidate.is_some() && support > 0.015 * total {
        frame.harmonic_share = Some(harmonic / support);
    }
    // A single resolved line can be almost perfectly periodic. Keep it
    // separate even when autocorrelation returns an in-range subharmonic.
    frame.kind = if tonal / total >= 0.94 {
        Kind::Tonal
    } else if frame.harmonic_share.is_some_and(|s| s >= 0.63) {
        frame.f0_hz = candidate;
        if periodicity >= 0.70 && upper / total < 0.24 {
            Kind::Voiced
        } else {
            Kind::Mixed
        }
    } else if periodicity < 0.48 && (lp < 0.65 || upper / total > 0.85) {
        Kind::Aperiodic
    } else {
        Kind::Uncertain
    };
    frame
}

impl Track {
    pub fn binding(&self) -> ClipBinding {
        self.binding
    }
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }
    pub fn json(&self) -> String {
        let b = self.binding;
        let mut out = format!(
            "{{\"schema\":\"this.phonation/1\",\"wavSha256\":\"{}\",\"pcmSha256\":\"{}\",\"rate\":{},\"samples\":{},\"windowMs\":40,\"hopMs\":10,\"frames\":[",
            hex(&b.wav_sha256),
            hex(&b.pcm_sha256),
            b.rate,
            b.samples
        );
        for (i, f) in self.frames.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write!(out,"{{\"first\":{},\"end\":{},\"kind\":\"{}\",\"dbfs\":{},\"periodicity\":{},\"lowPeriodicity\":{},\"f0Hz\":{},\"harmonicShare\":{},\"upperShare\":{},\"toneShare\":{},\"bandShare\":{}}}",
                f.first,f.end,f.kind.name(),num(f.dbfs),num(f.periodicity),num(f.low_periodicity),opt(f.f0_hz),opt(f.harmonic_share),opt(f.upper_share),opt(f.tone_share),opt(f.band_share)).unwrap();
        }
        let a = self.whole();
        write!(out, "],\"summary\":{{\"stationary\":{},\"clippedSamples\":{},\"cancellation\":{},\"quiet\":{},\"tonal\":{},\"voiced\":{},\"mixed\":{},\"aperiodic\":{},\"uncertain\":{},\"medianF0Hz\":{}}}}}",self.stationary(),self.full_scale_samples(),self.downmix_cancellation(),a.quiet,a.tonal,a.voiced,a.mixed,a.aperiodic,a.uncertain,opt(a.median_f0_hz)).unwrap();
        out
    }
}

/// Acoustic expectation supplied *after* observation. Both frication and
/// whisper need energy. Aperiodic noise alone cannot identify either one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expectation {
    Voiced,
    VoicedFricative,
    Unvoiced,
    Whisper,
    Quiet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finding {
    Compatible,
    Contradicted,
    Inconclusive,
}

/// Counts refer to overlapping windows, never to independent trials.
#[derive(Clone, Debug)]
pub struct Evidence {
    pub first: u32,
    pub end: u32,
    pub quiet: usize,
    pub tonal: usize,
    pub voiced: usize,
    pub mixed: usize,
    pub aperiodic: usize,
    /// Subset with a prominent low/mid band. A conservative whisper cue.
    pub shaped_noise: usize,
    pub uncertain: usize,
    pub median_f0_hz: Option<f64>,
}
impl Evidence {
    pub fn windows(&self) -> usize {
        self.quiet + self.tonal + self.voiced + self.mixed + self.aperiodic + self.uncertain
    }

    /// Counts meeting and contradicting, this local condition.
    /// The remainder is unresolved, including voiced energy without evidence
    /// of turbulence when both are requested.
    fn votes(&self, target: Expectation) -> (usize, usize) {
        let periodic = self.voiced + self.mixed;
        let absent = self.quiet + self.tonal;
        match target {
            Expectation::Voiced => (periodic, absent + self.aperiodic),
            Expectation::VoicedFricative => (self.mixed, absent + self.aperiodic),
            Expectation::Whisper => (self.shaped_noise, absent + periodic),
            Expectation::Unvoiced => (self.aperiodic, absent + periodic),
            Expectation::Quiet => (self.quiet, self.windows() - self.quiet),
        }
    }

    /// A single frame can inform search but cannot decide even local compatibility.
    pub fn check(&self, target: Expectation) -> Finding {
        let n = self.windows();
        let (yes, no) = self.votes(target);
        if n < 2 {
            Finding::Inconclusive
        } else if 3 * no >= 2 * n {
            Finding::Contradicted
        } else if 3 * yes >= 2 * n {
            Finding::Compatible
        } else {
            Finding::Inconclusive
        }
    }

    /// Bounded experimental search cost. Unresolved equal to a half error.
    /// Lack of a complete window must remain missing, never a perfect match.
    pub fn loss(&self, target: Expectation) -> Option<f64> {
        let n = self.windows();
        let (yes, no) = self.votes(target);
        (n > 0).then(|| (no as f64 + 0.5 * (n - yes - no) as f64) / n as f64)
    }
}

impl Track {
    /// Channel samples at |x| >= 0.9999. Indicates risk, not proof of clipping.
    pub fn full_scale_samples(&self) -> usize {
        self.source.rails
    }
    /// More than 20 dB RMS lost mixing stereo to mono.
    pub fn downmix_cancellation(&self) -> bool {
        self.source.cancellation
    }

    /// Near-constant periodic carrier over a complete 300 ms interval (27
    /// overlapping frames). Flag for review, also possible on sustained vowels.
    pub fn stationary(&self) -> bool {
        self.frames.windows(27).any(|run| {
            let (mut lo, mut hi, mut min_db, mut max_db) =
                (f64::INFINITY, 0f64, f64::INFINITY, f64::NEG_INFINITY);
            run.iter().all(|fr| {
                let Some(f) = fr.f0_hz else {
                    return false;
                };
                lo = lo.min(f);
                hi = hi.max(f);
                min_db = min_db.min(fr.dbfs);
                max_db = max_db.max(fr.dbfs);
                hi / lo < 2f64.powf(0.1 / 12.) && max_db - min_db < 0.5
            })
        })
    }

    pub fn whole(&self) -> Evidence {
        self.region(0, self.binding.samples)
            .expect("validated clip")
    }

    /// The same clock for a phone, diphone, word, or phrase. Windows crossing
    /// a boundary are excluded, never split, padded or assigned by centre.
    pub fn region(&self, first: u32, end: u32) -> Result<Evidence, &'static str> {
        if first >= end || end > self.binding.samples {
            return Err("invalid phonation interval");
        }
        let mut a = Evidence {
            first,
            end,
            quiet: 0,
            tonal: 0,
            voiced: 0,
            mixed: 0,
            aperiodic: 0,
            shaped_noise: 0,
            uncertain: 0,
            median_f0_hz: None,
        };
        let start = self.frames.partition_point(|f| f.first < first);
        let mut pitches = Vec::new();
        for f in self.frames[start..].iter().take_while(|f| f.end <= end) {
            match f.kind {
                Kind::Quiet => a.quiet += 1,
                Kind::Tonal => a.tonal += 1,
                Kind::Voiced => a.voiced += 1,
                Kind::Mixed => a.mixed += 1,
                Kind::Aperiodic => {
                    a.aperiodic += 1;
                    if f.band_share.is_some_and(|p| p >= 0.18) {
                        a.shaped_noise += 1;
                    }
                }
                Kind::Uncertain => a.uncertain += 1,
            }
            if let Some(hz) = f.f0_hz {
                pitches.push(hz);
            }
        }
        a.median_f0_hz = crate::median(pitches);
        Ok(a)
    }

    /// Return one result per input span in order. Never infer intent from
    /// labels or validate their provenance by matching the file hash.
    pub fn partition(&self, p: &BoundPartition) -> Result<Vec<Evidence>, &'static str> {
        if p.binding() != self.binding {
            return Err("PCM binding mismatch");
        }
        p.spans()
            .iter()
            .map(|s| self.region(s.first, s.end))
            .collect()
    }
}
