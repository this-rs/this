//! Interaural observations from the two delivered channels, before any downmix.
use super::check_pcm_clock;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Interaural {
    /// Positive when the right channel arrives later.
    pub right_delay_samples: f64,
    /// Whole-clip AC RMS ratio in dB. Positive when the right side is louder.
    pub right_minus_left_db: f64,
    /// Signed normalized correlation at the strongest integer lag by magnitude.
    pub correlation: f64,
    /// The peak reached the search boundary. Its delay may be underestimated.
    pub at_limit: bool,
}

/// Estimate one dominant delay and level difference in [left, right] PCM.
/// Search ±1 ms (rounded to samples), with parabolic refinement inside the
/// search interval. Subtract each channel's mean before zero extension and
/// use full-clip energies at every lag. Silence or DC on either side fails.
/// Reflection, periodicity and motion can all make the peak ambiguous.
pub fn interaural_pcm16(rate: u32, pcm: &[[i16; 2]]) -> Result<Interaural, &'static str> {
    check_pcm_clock(rate, pcm.len())?;
    let mean = |i: usize| pcm.iter().map(|p| f64::from(p[i])).sum::<f64>() / pcm.len() as f64;
    let (left, right) = (mean(0), mean(1));
    let power = |i: usize, dc: f64| {
        pcm.iter()
            .map(|p| (f64::from(p[i]) - dc).powi(2))
            .sum::<f64>()
    };
    let (a, b) = (power(0, left), power(1, right));
    if a == 0. || b == 0. {
        return Err("both channels must vary");
    }

    let limit = ((rate + 500) / 1000) as usize;
    let scale = (a * b).sqrt();
    let mut peaks = Vec::with_capacity(2 * limit + 1);
    for k in 0..=2 * limit {
        let l = &pcm[limit.saturating_sub(k)..];
        let r = &pcm[k.saturating_sub(limit)..];
        let dot = l
            .iter()
            .zip(r)
            .map(|(x, y)| (f64::from(x[0]) - left) * (f64::from(y[1]) - right))
            .sum::<f64>();
        peaks.push((dot / scale).clamp(-1., 1.));
    }
    // Keep the sign of a polarity reversal instead of reporting a secondary
    // positive peak as the delay. Break ties in favour of shorter delays.
    let mut best = limit;
    for (i, p) in peaks.iter().enumerate() {
        if p.abs() > peaks[best].abs()
            || (p.abs() == peaks[best].abs() && i.abs_diff(limit) < best.abs_diff(limit))
        {
            best = i;
        }
    }
    let correlation = peaks[best];
    if correlation == 0. {
        return Err("no common signal in the delay window");
    }
    let at_limit = best.abs_diff(limit) == limit;
    let mut delay = best as f64 - limit as f64;
    if !at_limit {
        let (lo, hi) = (peaks[best - 1], peaks[best + 1]);
        let curvature = lo - 2. * correlation + hi;
        if curvature != 0. {
            delay += (0.5 * (lo - hi) / curvature).clamp(-0.5, 0.5);
        }
    }
    Ok(Interaural {
        right_delay_samples: delay,
        right_minus_left_db: 10. * (b / a).log10(),
        correlation,
        at_limit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse, stereo_pcm16_wav};

    #[test]
    fn every_pcm16_value_survives_in_each_channel() {
        let pcm: Vec<_> = (i16::MIN..=i16::MAX).map(|x| [x, !x]).collect();
        let wav = stereo_pcm16_wav(44100, &pcm).unwrap();
        assert_eq!(wav.len(), 44 + pcm.len() * 4);
        let w = parse(&wav).unwrap();
        assert_eq!((w.rate, w.channels, w.mono.len()), (44100, 2, pcm.len()));
        for (&want, &got) in pcm.as_flattened().iter().zip(&w.interleaved) {
            assert_eq!(got * 32768., f64::from(want));
        }
    }

    #[test]
    fn duration_counts_frames_and_delay_requires_two_varying_channels() {
        for (rate, n) in [(7999, 400), (8000, 399), (8000, 480001), (96001, 4800)] {
            let pcm = vec![[1, 2]; n];
            assert!(stereo_pcm16_wav(rate, &pcm).is_err());
            assert!(interaural_pcm16(rate, &pcm).is_err());
        }
        let mut pcm = [[0, 0]; 400];
        assert!(stereo_pcm16_wav(8000, &pcm).is_ok());
        assert!(interaural_pcm16(8000, &pcm).is_err());
        pcm[42][0] = 100;
        assert!(interaural_pcm16(8000, &pcm).is_err());
        for p in &mut pcm {
            p[1] = -12345;
        }
        assert!(interaural_pcm16(8000, &pcm).is_err());
    }

    #[test]
    fn delay_gain_and_polarity_survive_offsets_and_channel_exchange() {
        for (lag, gain) in [(0, 1), (17, 2), (25, -2), (44, 1)] {
            let mut pcm = [[471, -323]; 2205];
            for (i, v) in [1200, 4000, -3700, -1500].into_iter().enumerate() {
                pcm[200 + i][0] += v;
                pcm[200 + i + lag][1] += gain * v;
            }
            for sign in [1., -1.] {
                let p = interaural_pcm16(44100, &pcm).unwrap();
                assert_eq!(p.right_delay_samples, sign * lag as f64);
                assert_eq!(p.at_limit, lag == 44);
                assert_eq!(p.correlation, f64::from(gain.signum()));
                let db = 20. * f64::from(gain).abs().log10();
                assert!((p.right_minus_left_db - sign * db).abs() < 1e-10);
                for frame in &mut pcm {
                    frame.swap(0, 1);
                }
            }
        }
    }

    #[test]
    fn smooth_pulse_recovers_fractional_delay() {
        let pulse = |x: f64| (18000. * (-(x / 7.).powi(2)).exp()).round() as i16;
        let pcm: Vec<_> = (-2400..2400)
            .map(|x| [pulse(f64::from(x)), pulse(f64::from(x) - 13.25)])
            .collect();
        let p = interaural_pcm16(48000, &pcm).unwrap();
        assert!((p.right_delay_samples - 13.25).abs() < 0.01);
        assert!(p.correlation > 0.99);
    }
}
