//! Experimental mono receiver. All times are half-open PCM sample intervals.
//! The masks are explicit test hypotheses, with no SPL or listener calibration.
pub mod articulation;
pub mod phonation;
pub mod playback;

use super::{
    Analysis, BoundPartition, ClipBinding, Wav, array, db, hann_fft, hex, num, opt, parse, powdb,
    rms,
};

// round((10^(2 i / 21.4) - 1) / 0.00437) Hz. The final edge is Nyquist.
const EDGES: &[u32] = &[
    55, 123, 208, 312, 442, 603, 803, 1051, 1358, 1739, 2212, 2798, 3525, 4426, 5544, 6930, 8649,
    10781, 13424, 16702, 20767, 25808, 32060, 39813,
];

struct Frame {
    power: Vec<f64>,
    below_mask: f64,
}

/// Decode and bind one complete WAV. Downmix and admission match `analyze_wav`.
pub fn hear_wav(bytes: &[u8]) -> Result<Auditory, &'static str> {
    Ok(Auditory::new(parse(bytes)?))
}

/// A continuous sequence of receiver frames. Mask memory survives label boundaries.
pub struct Auditory {
    source: phonation::Source,
    binding: ClipBinding,
    channels: usize,
    mono: Vec<f64>,
    width: usize,
    hop: usize,
    upper_hz: Vec<f64>,
    frames: Vec<Frame>,
}

#[derive(Clone, Debug)]
pub struct EarEstimate {
    pub first: u32,
    pub end: u32,
    pub rms_dbfs: f64,
    /// Absolute difference across the left boundary, absent at sample zero.
    pub onset_step: Option<f64>,
    /// Maximum absolute first difference wholly inside the interval.
    pub max_step: f64,
    /// Second sample of the first largest step. None for a constant interval.
    pub max_step_sample: Option<u32>,
    /// Mean integrated powers in dB relative to full scale squared. Empty if
    /// the interval contains no complete receiver frame.
    pub band_power_dbfs: Vec<f64>,
    /// Fraction of frame power in bands under the experimental mask.
    pub masked_fraction: Option<f64>,
    pub usable_frames: usize,
    rate: u32,
    power: Vec<f64>,
}

#[derive(Clone, Debug)]
pub struct EarContrast {
    pub duration_delta_seconds: f64,
    pub rms_delta_db: f64,
    /// Shared full band extent. Different rates exclude both final partial bands.
    pub upper_hz: f64,
    /// Total variation of normalized spectral power, 0 to 1. Absent on
    /// silence or insufficient support. A gain change alone gives zero.
    pub shape_distance: Option<f64>,
}

impl EarEstimate {
    /// Compare phone, diphone, word or longer regions in caller-selected contexts.
    pub fn contrast(&self, other: &Self) -> EarContrast {
        let common = self.rate.min(other.rate);
        let full = EDGES.partition_point(|&hz| 2 * hz < common);
        let same_rate = self.rate == other.rate;
        let bands = full + usize::from(same_rate);
        let shape_distance = self
            .power
            .get(..bands)
            .zip(other.power.get(..bands))
            .and_then(|(a, b)| {
                let (x, y) = (a.iter().sum::<f64>(), b.iter().sum::<f64>());
                (x > 0. && y > 0.).then(|| {
                    (0.5 * a
                        .iter()
                        .zip(b)
                        .map(|(p, q)| (p / x - q / y).abs())
                        .sum::<f64>())
                    .min(1.)
                })
            });
        let duration = |e: &Self| (f64::from(e.end) - f64::from(e.first)) / f64::from(e.rate);
        EarContrast {
            duration_delta_seconds: duration(other) - duration(self),
            rms_delta_db: other.rms_dbfs - self.rms_dbfs,
            upper_hz: if same_rate {
                common as f64 / 2.
            } else {
                EDGES[full - 1] as f64
            },
            shape_distance,
        }
    }
}

/// A pair of adjacent candidate periods around an existing F0 measurement.
/// This is a waveform residual, not an observation of vocal fold motion.
#[derive(Clone, Debug)]
pub struct PeriodEstimate {
    pub first: u32,
    pub lag: u32,
    /// Sum of squared differences / sum of both periods' energies (0 to 2).
    pub relative_residual: f64,
}

#[derive(Clone, Debug)]
pub struct NoiseComparison {
    pub signal: ClipBinding,
    pub noise: ClipBinding,
    /// Broadband digital ratio of sample energies. Absent for a silent track.
    pub snr_db: Option<f64>,
    /// Share of signal power in cells with equal or stronger concurrent noise.
    pub noise_dominated_fraction: Option<f64>,
}

// Integrate two-sided FFT power via the nonnegative frequencies (Parseval).
fn powers(x: &[f64], n: usize, ends: &[usize]) -> Vec<f64> {
    let (re, im, _, sum_sq) = hann_fft(x, n);
    let mut first = 0;
    ends.iter()
        .map(|&end| {
            let p = (first..end)
                .map(|k| {
                    let factor = if k == 0 || k == n / 2 { 1. } else { 2. };
                    factor * (re[k] * re[k] + im[k] * im[k])
                })
                .sum::<f64>();
            first = end;
            p / (n as f64 * sum_sq)
        })
        .collect()
}

// Upward spread is stronger. History is prior power with a 40 ms e-fold time.
// Constants define a repeatable perturbation test, not clinical thresholds.
fn mask(power: &[f64], memory: &mut [f64], decay: f64) -> f64 {
    let mut below = 0.;
    for (i, &p) in power.iter().enumerate() {
        let lower = if i == 0 { 0. } else { power[i - 1] };
        let higher = power.get(i + 1).copied().unwrap_or(0.);
        let threshold = (0.1 * lower).max(0.025 * higher).max(memory[i] * 0.1);
        if p < threshold {
            below += p;
        }
        memory[i] = p.max(memory[i]) * decay;
    }
    below
}

impl Auditory {
    pub(super) fn new(w: Wav) -> Self {
        let binding = w.binding();
        let source = phonation::Source::from_wav(&w);
        let Wav {
            rate,
            channels,
            mono,
            ..
        } = w;
        let width = rate / 50;
        let hop = rate / 200;
        let n = width.next_power_of_two();
        let upper_hz = EDGES
            .iter()
            .map(|&x| x as f64)
            .take_while(|&x| x < rate as f64 / 2.)
            .chain([rate as f64 / 2.])
            .collect::<Vec<_>>();
        let mut ends = EDGES
            .iter()
            .take(upper_hz.len() - 1)
            .map(|&hz| (hz as usize * n).div_ceil(rate))
            .collect::<Vec<_>>();
        ends.push(n / 2 + 1);
        let decay = (-(hop as f64) / (0.04 * rate as f64)).exp();
        let mut memory = vec![0.; ends.len()];
        let frames = mono
            .windows(width)
            .step_by(hop)
            .map(|x| {
                let power = powers(x, n, &ends);
                let below_mask = mask(&power, &mut memory, decay);
                Frame { power, below_mask }
            })
            .collect();
        Self {
            source,
            binding,
            channels,
            mono,
            width,
            hop,
            upper_hz,
            frames,
        }
    }

    pub fn binding(&self) -> ClipBinding {
        self.binding
    }

    /// Exclusive upper edges, except that the last band includes Nyquist.
    pub fn upper_hz(&self) -> &[f64] {
        &self.upper_hz
    }

    pub fn summary(&self) -> EarEstimate {
        self.measure(0, self.mono.len())
    }

    /// Exact time-domain quantities plus complete windows on the global grid.
    pub fn region(&self, first: u32, end: u32) -> Result<EarEstimate, &'static str> {
        if first >= end || end > self.binding.samples {
            return Err("invalid sample interval");
        }
        Ok(self.measure(first as usize, end as usize))
    }

    /// One output per bound input span, including silence, in original order.
    pub fn partition(&self, p: &BoundPartition) -> Result<Vec<EarEstimate>, &'static str> {
        if self.binding != p.binding() {
            return Err("auditory partition binding mismatch");
        }
        p.spans()
            .iter()
            .map(|s| self.region(s.first, s.end))
            .collect()
    }

    fn measure(&self, first: usize, end: usize) -> EarEstimate {
        let x = &self.mono[first..end];
        let onset_step = first.checked_sub(1).map(|i| (x[0] - self.mono[i]).abs());
        let (mut max_step, mut max_step_sample) = (0., None);
        for (i, pair) in x.windows(2).enumerate() {
            let d = (pair[1] - pair[0]).abs();
            if d > max_step {
                max_step = d;
                max_step_sample = Some((first + i + 1) as u32);
            }
        }
        let start = first.div_ceil(self.hop);
        let stop = end.checked_sub(self.width).map_or(0, |x| x / self.hop + 1);
        let frames = &self.frames[start.min(stop)..stop];
        let mut power = if frames.is_empty() {
            Vec::new()
        } else {
            vec![0.; self.upper_hz.len()]
        };
        let mut below = 0.;
        for frame in frames {
            for (p, bin) in power.iter_mut().zip(&frame.power) {
                *p += bin;
            }
            below += frame.below_mask;
        }
        let total = power.iter().sum::<f64>();
        let band_power_dbfs = power
            .iter()
            .map(|&p| powdb(p / frames.len() as f64))
            .collect();
        EarEstimate {
            first: first as u32,
            end: end as u32,
            rms_dbfs: db(rms(x)),
            onset_step,
            max_step,
            max_step_sample,
            band_power_dbfs,
            masked_fraction: (total > 0.).then(|| (below / total).min(1.)),
            usable_frames: frames.len(),
            rate: self.binding.rate,
            power,
        }
    }

    /// Use sample positions and F0 candidates from the same admitted PCM.
    pub fn periods(&self, a: &Analysis) -> Result<Vec<PeriodEstimate>, &'static str> {
        if self.binding != a.binding() {
            return Err("auditory F0 binding mismatch");
        }
        let rate = self.binding.rate as f64;
        Ok(a.frames()
            .iter()
            .filter_map(|frame| {
                let lag = (rate / frame.f0_hz_candidate?).round() as usize;
                let first = ((rate * frame.seconds).round() as usize).checked_sub(lag)?;
                let (left, right) = self.mono.get(first..first + lag * 2)?.split_at(lag);
                let mut energy = 0.;
                let mut residual = 0.;
                for (p, q) in left.iter().zip(right) {
                    residual += (p - q) * (p - q);
                    energy += p * p + q * q;
                }
                (energy > 0.).then(|| PeriodEstimate {
                    first: first as u32,
                    lag: lag as u32,
                    relative_residual: (residual / energy).min(2.),
                })
            })
            .collect())
    }

    /// Requires *separate* synchronized signal and noise stems supplied by the
    /// caller. Matching dimensions do not establish synchronization or isolation.
    pub fn with_noise(&self, noise: &Self) -> Result<NoiseComparison, &'static str> {
        if self.binding.rate != noise.binding.rate || self.binding.samples != noise.binding.samples
        {
            return Err("different stem clocks or lengths");
        }
        let (x, y) = (rms(&self.mono), rms(&noise.mono));
        let mut total = 0.;
        let mut dominated = 0.;
        for (s, n) in self.frames.iter().zip(&noise.frames) {
            for (&power, &masker) in s.power.iter().zip(&n.power) {
                total += power;
                if power <= masker {
                    dominated += power;
                }
            }
        }
        Ok(NoiseComparison {
            signal: self.binding,
            noise: noise.binding,
            snr_db: (x > 0. && y > 0.).then(|| 20. * (x / y).log10()),
            noise_dominated_fraction: if total > 0. {
                Some(dominated / total)
            } else {
                None
            },
        })
    }

    /// Compact report, separate from the existing speech-diagnostic/2 schema.
    pub fn json(&self) -> String {
        let s = self.summary();
        format!(
            concat!(
                "{{\"schema\":\"this.auditory/1\",\"wavSha256\":\"{}\",\"pcmSha256\":\"{}\",",
                "\"rate\":{},\"channels\":{},\"samples\":{},\"windowSamples\":{},\"hopSamples\":{},",
                "\"upperHz\":[{}],\"bandPowerDbfs\":[{}],\"usableFrames\":{},\"rmsDbfsMono\":{},",
                "\"maxStep\":{:.9},\"maxStepSample\":{},\"maskedFraction\":{}}}"
            ),
            hex(&self.binding.wav_sha256),
            hex(&self.binding.pcm_sha256),
            self.binding.rate,
            self.channels,
            self.binding.samples,
            self.width,
            self.hop,
            array(&self.upper_hz),
            array(&s.band_power_dbfs),
            s.usable_frames,
            num(s.rms_dbfs),
            s.max_step,
            s.max_step_sample.map_or("null".into(), |i| i.to_string()),
            opt(s.masked_fraction)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LabelProvenance, PhoneSpan, analyze_wav, review_regressions::tone_wav};
    use std::f64::consts::TAU;

    fn tone(rate: u32, hz: u32, gain: i16) -> Vec<u8> {
        tone_wav(rate, rate / 10, |i| {
            let phase = TAU * f64::from((hz * i) % rate) / f64::from(rate);
            gain * (4000. * phase.sin()).round() as i16
        })
    }

    #[test]
    fn total_power_matches_window_energy_even_at_endpoints() {
        for rate in [8000, 11025, 44100, 48000, 96000] {
            for mode in 0..3 {
                let b = tone_wav(rate, rate / 10, |i| match mode {
                    0 => 8192,
                    1 if i % 2 == 0 => 8192,
                    1 => -8192,
                    _ => (i * 31337) as i16,
                });
                let a = hear_wav(&b).unwrap();
                let (mut expected, mut norm) = (0., 0.);
                for i in 0..a.width {
                    let w = (std::f64::consts::PI * i as f64 / (a.width - 1) as f64).sin();
                    expected += a.mono[i].powi(2) * w.powi(4);
                    norm += w.powi(4);
                }
                let actual = a.frames[0].power.iter().sum::<f64>();
                assert!((actual - expected / norm).abs() < 1e-12);
                assert_eq!(a.upper_hz().last(), Some(&(rate as f64 / 2.)));
                assert!(a.upper_hz().windows(2).all(|p| p[0] < p[1]));
            }
        }
    }

    #[test]
    fn masking_is_asymmetric_local_and_decays() {
        assert_eq!(mask(&[1., 0.05, 0.], &mut [0.; 3], 0.5), 0.05);
        assert_eq!(mask(&[0., 0.05, 1.], &mut [0.; 3], 0.5), 0.);
        assert_eq!(mask(&[1., 0., 0.05], &mut [0.; 3], 0.5), 0.);
        let mut history = [0.];
        assert_eq!(mask(&[1.], &mut history, 0.5), 0.);
        assert_eq!(mask(&[0.04], &mut history, 0.5), 0.04);
        assert_eq!(mask(&[0.04], &mut history, 0.5), 0.);
    }

    #[test]
    fn memory_crosses_labels_but_does_not_change_measured_power() {
        let b = tone_wav(8000, 800, |i| if i < 400 { 8192 } else { 1024 });
        let a = hear_wav(&b).unwrap();
        let after = a.region(400, 560).unwrap();
        let alone = hear_wav(&tone_wav(8000, 800, |_| 1024))
            .unwrap()
            .region(400, 560)
            .unwrap();
        assert_eq!(after.band_power_dbfs, alone.band_power_dbfs);
        assert!(after.masked_fraction.unwrap() > 0.99);
        // A DC signal still has Hann leakage. The first band survives
        // and the adjacent band falls under the simultaneous mask.
        let total = alone.power.iter().sum::<f64>();
        let below = alone.masked_fraction.unwrap() * total;
        assert!(below >= alone.power[1] && below <= total - alone.power[0]);
        assert!(alone.power[0] > total * 0.9);
    }

    #[test]
    fn antiphase_can_cancel_and_nonfinite_pcm_is_rejected() {
        let mut b = tone_wav(8000, 1600, |i| if i % 2 == 0 { 8192 } else { -8192 });
        b[22..24].copy_from_slice(&2u16.to_le_bytes());
        b[28..32].copy_from_slice(&32000u32.to_le_bytes());
        b[32..34].copy_from_slice(&4u16.to_le_bytes());
        assert_eq!(hear_wav(&b).unwrap().summary().masked_fraction, None);
        assert!(analyze_wav(&b).unwrap().summary().sample_peak_dbfs > -13.);
        b[20..22].copy_from_slice(&3u16.to_le_bytes());
        b[22..24].copy_from_slice(&1u16.to_le_bytes());
        b[34..36].copy_from_slice(&32u16.to_le_bytes());
        b[44..48].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(
            hear_wav(&b).err(),
            Some("PCM non fini / amplitude hors limite")
        );
    }

    #[test]
    fn gain_change_is_separate_from_shape_and_clock() {
        let a = hear_wav(&tone(8000, 1000, 1)).unwrap().summary();
        let b = hear_wav(&tone(8000, 1000, 2)).unwrap().summary();
        let c = hear_wav(&tone(48000, 2400, 1)).unwrap().summary();
        let gain = a.contrast(&b);
        assert!((gain.rms_delta_db - 6.0206).abs() < 0.0001);
        assert_eq!(gain.shape_distance, Some(0.));
        assert_eq!(gain.upper_hz, 4000.);
        assert_eq!(a.masked_fraction, b.masked_fraction);
        let change = a.contrast(&c);
        assert_eq!(change.upper_hz, 3525.);
        assert!(change.shape_distance.unwrap() > 0.99);
        assert_eq!(change.duration_delta_seconds, 0.);
    }

    #[test]
    fn partition_steps_are_bound_to_actual_samples() {
        let b = tone_wav(8000, 800, |i| if i < 400 { 0 } else { 16384 });
        let a = analyze_wav(&b).unwrap();
        let h = hear_wav(&b).unwrap();
        let span = |first, end, label: &str| PhoneSpan {
            first,
            end,
            phone: label.to_owned(),
            concurrent_glide: None,
        };
        let p = BoundPartition::new(
            &a,
            a.binding(),
            vec![
                span(0, 400, "sil"),
                span(400, 799, "a"),
                span(799, 800, "b"),
            ],
            LabelProvenance::CallerBoundUnverified,
        )
        .unwrap();
        let e = h.partition(&p).unwrap();
        assert_eq!(h.summary().max_step_sample, Some(400));
        assert_eq!(h.summary().max_step, 0.5);
        assert_eq!(e[0].onset_step, None);
        assert_eq!(e[0].masked_fraction, None);
        assert_eq!(e[1].onset_step, Some(0.5));
        assert_eq!(e[1].max_step, 0.);
        assert_eq!(e[1].usable_frames, 6);
        assert_eq!(e[2].usable_frames, 0);
        assert!(e[2].band_power_dbfs.is_empty());
        assert_eq!(e[1].contrast(&e[2]).shape_distance, None);
        assert_eq!(e[0].contrast(&e[1]).shape_distance, None);
        assert!(h.region(0, 0).is_err());
        assert!(h.region(0, u32::MAX).is_err());
        let other = hear_wav(&tone(8000, 1000, 1)).unwrap();
        assert!(other.partition(&p).is_err());
        assert!(other.periods(&a).is_err());
    }

    #[test]
    fn pitch_residual_checks_adjacent_actual_periods() {
        let b = tone(8000, 200, 1);
        let a = analyze_wav(&b).unwrap();
        let periods = hear_wav(&b).unwrap().periods(&a).unwrap();
        assert!(periods.len() >= 3);
        assert!(
            periods
                .iter()
                .all(|p| p.lag == 40 && p.relative_residual == 0.)
        );
        let silent = tone(8000, 0, 1);
        assert!(
            hear_wav(&silent)
                .unwrap()
                .periods(&analyze_wav(&silent).unwrap())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn separate_noise_stems_need_matching_clocks_and_nonzero_energy() {
        let a = hear_wav(&tone(16000, 1000, 1)).unwrap();
        let b = hear_wav(&tone(16000, 1000, 2)).unwrap();
        let c = hear_wav(&tone(16000, 2000, 2)).unwrap();
        let aligned = a.with_noise(&b).unwrap();
        assert!((aligned.snr_db.unwrap() + 6.0206).abs() < 0.0001);
        assert_eq!(aligned.noise_dominated_fraction, Some(1.));
        let off_band = a.with_noise(&c).unwrap();
        assert!((off_band.snr_db.unwrap() + 6.0206).abs() < 0.001);
        assert!(off_band.noise_dominated_fraction.unwrap() < 0.001);
        let silence = hear_wav(&tone(16000, 0, 0)).unwrap();
        assert_eq!(a.with_noise(&silence).unwrap().snr_db, None);
        assert_eq!(
            silence.with_noise(&a).unwrap().noise_dominated_fraction,
            None
        );
        assert!(
            a.with_noise(&hear_wav(&tone(8000, 1000, 1)).unwrap())
                .is_err()
        );
        assert!(
            a.with_noise(&hear_wav(&tone_wav(16000, 1599, |_| 0)).unwrap())
                .is_err()
        );
    }
}
