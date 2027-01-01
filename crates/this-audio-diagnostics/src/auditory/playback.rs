//! Digital playback comparison for the *same* utterance on a shared clock.
//! Compare each output channel to the mono source before testing the downmix.
//! No delay search, resampling, gain matching or trimming of quiet portions.
use super::{Auditory, ClipBinding, hex, opt, parse};

#[derive(Debug)]
pub struct ChannelError {
    pub changed_samples: u32,
    pub first_difference: Option<u32>,
    pub max_error: f64,
    pub max_error_sample: Option<u32>,
    /// Least-squares projection onto the source. Negative means anticorrelation.
    pub signed_gain: Option<f64>,
    /// 10 log10(sum(source²) / sum((received - source)²)).
    /// Undefined for an exact copy or a silent source.
    pub signal_to_error_db: Option<f64>,
    /// Largest RMS difference in disjoint 10 ms blocks, including the tail.
    pub worst_block_rms: f64,
    pub worst_block_first: Option<u32>,
    pub full_scale_samples: u32,
}

#[derive(Debug)]
pub struct Playback {
    pub source: ClipBinding,
    pub output: ClipBinding,
    pub channels: Vec<ChannelError>,
    pub downmix: ChannelError,
    /// Sum of absolute ERB power differences / sum of both powers,
    /// over matching complete frames. Undefined if both have no support.
    pub erb_error: Option<f64>,
}

fn compare(x: &[f64], y: &[f64], step: usize, rate: u32) -> ChannelError {
    let (mut reference, mut difference, mut projection) = (0., 0., 0.);
    let mut result = ChannelError {
        changed_samples: 0,
        first_difference: None,
        max_error: 0.,
        max_error_sample: None,
        signed_gain: None,
        signal_to_error_db: None,
        worst_block_rms: 0.,
        worst_block_first: None,
        full_scale_samples: 0,
    };
    let mut start = 0;
    for block in 1u64.. {
        // Absolute rational positions avoid accumulating drift at 11025 Hz.
        let end = ((block * u64::from(rate) / 100) as usize).min(x.len());
        let mut energy = 0.;
        for i in start..end {
            let actual = y[i * step];
            let error = (actual - x[i]).abs();
            if error != 0. {
                result.changed_samples += 1;
                result.first_difference.get_or_insert(i as u32);
            }
            if error > result.max_error {
                result.max_error = error;
                result.max_error_sample = Some(i as u32);
            }
            result.full_scale_samples += u32::from(actual.abs() >= 0.9999);
            reference += x[i] * x[i];
            projection += x[i] * actual;
            energy += error * error;
        }
        difference += energy;
        let rms = (energy / (end - start) as f64).sqrt();
        if rms > result.worst_block_rms {
            result.worst_block_rms = rms;
            result.worst_block_first = Some(start as u32);
        }
        if end == x.len() {
            break;
        }
        start = end;
    }
    if reference > 0. {
        result.signed_gain = Some(projection / reference);
        if difference > 0. {
            result.signal_to_error_db = Some(10. * (reference / difference).log10());
        }
    }
    result
}

/// Compare mono with mono or a dual-mono delivery. A mismatch in sample
/// count or rate is a failure, even if the waveforms might align after edits.
pub fn compare_playback(source: &[u8], output: &[u8]) -> Result<Playback, &'static str> {
    let a = parse(source)?;
    if a.channels != 1 {
        return Err("mono source required");
    }
    let b = parse(output)?;
    if a.rate != b.rate || a.mono.len() != b.mono.len() {
        return Err("playback clock or sample count mismatch");
    }
    let channels = (0..b.channels)
        .map(|i| compare(&a.mono, &b.interleaved[i..], b.channels, a.rate as u32))
        .collect();
    let downmix = compare(&a.mono, &b.mono, 1, a.rate as u32);
    let (x, y) = (Auditory::new(a), Auditory::new(b));
    let (mut sum, mut error) = (0., 0.);
    for (a, b) in x.frames.iter().zip(&y.frames) {
        for (&p, &q) in a.power.iter().zip(&b.power) {
            sum += p + q;
            error += (p - q).abs();
        }
    }
    Ok(Playback {
        source: x.binding(),
        output: y.binding(),
        channels,
        downmix,
        erb_error: if sum > 0. { Some(error / sum) } else { None },
    })
}

fn sample(i: Option<u32>) -> String {
    i.map_or_else(|| "null".into(), |n| n.to_string())
}
impl ChannelError {
    fn json(&self) -> String {
        format!(
            concat!(
                r#"{{"changedSamples":{},"firstDifference":{},"maxError":{},"maxErrorSample":{},"#,
                r#""signedGain":{},"signalToErrorDb":{},"worstBlockRms":{},"worstBlockFirst":{},"fullScaleSamples":{}}}"#
            ),
            self.changed_samples,
            sample(self.first_difference),
            self.max_error,
            sample(self.max_error_sample),
            opt(self.signed_gain),
            opt(self.signal_to_error_db),
            self.worst_block_rms,
            sample(self.worst_block_first),
            self.full_scale_samples
        )
    }
}
impl Playback {
    /// Equality of decoded amplitudes on every delivered channel.
    /// This also holds for two silent clips. It asserts no audibility.
    pub fn exact(&self) -> bool {
        self.channels.iter().all(|c| c.changed_samples == 0)
    }
    pub fn json(&self) -> String {
        format!(
            concat!(
                r#"{{"schema":"this.playback/1","sourceWavSha256":"{}","outputWavSha256":"{}","#,
                r#""rate":{},"samples":{},"exact":{},"channels":[{}],"downmix":{},"erbError":{}}}"#
            ),
            hex(&self.source.wav_sha256),
            hex(&self.output.wav_sha256),
            self.source.rate,
            self.source.samples,
            self.exact(),
            self.channels
                .iter()
                .map(ChannelError::json)
                .collect::<Vec<_>>()
                .join(","),
            self.downmix.json(),
            opt(self.erb_error)
        )
    }
}
