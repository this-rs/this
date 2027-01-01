//! Order-sensitive evidence on labelled PCM. No acoustic observation here
//! verifies a label, identifies its speaker, or authorizes calibration.

use super::{Auditory, BoundPartition, EDGES, powers};

/// The bands between these edges are represented at every admitted rate.
pub const NUCLEUS_EDGES_HZ: &[u32] = EDGES.first_chunk::<13>().unwrap();

/// Conditional distribution of integrated Hann power, dropping DC and the
/// regions below 55 and above 3525 Hz. The values describe spectral shape.
/// They are neither estimated formants nor an identity embedding.
#[derive(Clone, Debug)]
pub struct Nucleus {
    power: [f64; NUCLEUS_EDGES_HZ.len() - 1],
}

impl Nucleus {
    pub fn fractions(&self) -> &[f64] {
        &self.power
    }

    /// Hellinger distance (0..=1), independent of uniform linear gain.
    pub fn distance(&self, other: &Self) -> f64 {
        let squared = self
            .power
            .iter()
            .zip(other.power)
            .map(|(x, y)| (x.sqrt() - y.sqrt()).powi(2))
            .sum::<f64>();
        (0.5 * squared).sqrt().min(1.)
    }

    /// X = self. Positive if the observed X is closer to A than B.
    /// The caller must enforce disjoint recordings, texts and evaluation splits.
    pub fn abx_margin(&self, a: &Self, b: &Self) -> f64 {
        self.distance(b) - self.distance(a)
    }
}

/// A signed cue for closure followed by a burst. First differences weight
/// high frequencies and suppress DC. This can also respond to a click. It
/// does not identify a stop or estimate voice onset time.
#[derive(Clone, Debug)]
pub struct Release {
    /// (late - early) / (late + early) energy, last and first thirds.
    pub late_excess: f64,
    /// Second sample at the maximum absolute difference, earliest if tied.
    pub peak_step_sample: u32,
}

#[derive(Clone, Debug)]
pub struct Landmarks {
    pub first: u32,
    pub end: u32,
    /// Middle 20 ms. Missing for short, constant or unsupported windows.
    pub nucleus: Option<Nucleus>,
    /// First then last 20 ms, only if disjoint and both supported.
    pub transition: Option<[Nucleus; 2]>,
    /// At least 15 ms, with measurable changes in either outer third.
    pub release: Option<Release>,
}

fn nucleus(x: &[f64], rate: usize) -> Option<Nucleus> {
    let n = x.len().next_power_of_two();
    let ends = NUCLEUS_EDGES_HZ
        .iter()
        .map(|&hz| (hz as usize * n).div_ceil(rate))
        .chain([n / 2 + 1])
        .collect::<Vec<_>>();
    // Subtract a constant first so a constant float window is exactly zero.
    let mean = x.iter().map(|&v| v - x[0]).sum::<f64>() / x.len() as f64;
    let centered = x.iter().map(|&v| (v - x[0]) - mean).collect::<Vec<_>>();
    let bins = powers(&centered, n, &ends);
    let useful = &bins[1..NUCLEUS_EDGES_HZ.len()];
    let sum = useful.iter().sum::<f64>();
    // Reject windows where the only support is tiny spectral leakage.
    if sum <= 1e-4 * bins.iter().sum::<f64>() {
        return None;
    }
    Some(Nucleus {
        power: std::array::from_fn(|i| useful[i] / sum),
    })
}

fn release(x: &[f64], first: u32, rate: u32) -> Option<Release> {
    if x.len() < (15 * rate).div_ceil(1000) as usize {
        return None;
    }
    let third = x.len() / 3;
    let (mut early, mut late, mut peak, mut peak_step_sample) = (0., 0., 0., first);
    for (i, p) in x.windows(2).enumerate() {
        let power = (p[1] - p[0]).powi(2);
        if i + 1 < third {
            early += power;
        } else if i >= x.len() - third {
            late += power;
        }
        if power > peak {
            peak = power;
            peak_step_sample = first + i as u32 + 1;
        }
    }
    if late + early == 0. {
        return None;
    }
    Some(Release {
        late_excess: (late - early) / (late + early),
        peak_step_sample,
    })
}

impl Auditory {
    /// Reuse the receiver's mono samples, window width and power integration.
    /// All windows lie inside the supplied half-open interval. No padding
    /// with the next phone and no conditioning on its expected label.
    pub fn landmarks(&self, first: u32, end: u32) -> Result<Landmarks, &'static str> {
        if first >= end || end > self.binding.samples {
            return Err("invalid sample interval");
        }
        let x = &self.mono[first as usize..end as usize];
        let width = self.width;
        let at = |i| nucleus(&x[i..i + width], self.binding.rate as usize);
        let nucleus = x.len().checked_sub(width).and_then(|d| at(d / 2));
        let transition = if x.len() >= 2 * width {
            at(0).zip(at(x.len() - width)).map(|(a, b)| [a, b])
        } else {
            None
        };
        Ok(Landmarks {
            first,
            end,
            nucleus,
            transition,
            release: release(x, first, self.binding.rate),
        })
    }

    /// Exactly one result per input span, retaining unavailable observations.
    pub fn articulation(&self, p: &BoundPartition) -> Result<Vec<Landmarks>, &'static str> {
        if self.binding != p.binding() {
            return Err("articulation partition binding mismatch");
        }
        p.spans()
            .iter()
            .map(|s| self.landmarks(s.first, s.end))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        LabelProvenance, PhoneSpan, analyze_wav, auditory::hear_wav, review_regressions::tone_wav,
    };
    use std::f64::consts::TAU;

    fn tone(i: u32, hz: u32) -> i16 {
        (4000. * (TAU * f64::from((hz * i) % 16000) / 16000.).sin()).round() as i16
    }
    fn observe(f: impl Fn(u32) -> i16) -> Landmarks {
        hear_wav(&tone_wav(16000, 1600, f))
            .unwrap()
            .landmarks(0, 1600)
            .unwrap()
    }

    #[test]
    fn abx_separates_band_swaps_but_ignores_gain_and_polarity() {
        let a = observe(|i| tone(i, 500)).nucleus.unwrap();
        let b = observe(|i| tone(i, 2000)).nucleus.unwrap();
        let x = observe(|i| -2 * tone(i, 500)).nucleus.unwrap();
        assert_eq!(x.distance(&a), 0.);
        assert!(x.abx_margin(&a, &b) > 0.99);
        assert_eq!(x.abx_margin(&b, &a), -x.abx_margin(&a, &b));
        assert_eq!(x.abx_margin(&a, &a), 0.);
        assert!((x.fractions().iter().sum::<f64>() - 1.).abs() < 1e-12);
    }

    #[test]
    fn reversing_a_gesture_preserves_its_middle_but_swaps_its_edges() {
        let signal = |i| if i < 800 { tone(i, 500) } else { tone(i, 2000) };
        let a = observe(signal);
        let b = observe(|i| signal(1599 - i));
        assert!(a.nucleus.unwrap().distance(&b.nucleus.unwrap()) < 1e-12);
        let [a0, a1] = a.transition.unwrap();
        let [b0, b1] = b.transition.unwrap();
        assert!(a0.distance(&b0) > 0.99 && a1.distance(&b1) > 0.99);
        assert!(a0.distance(&b1) < 1e-12 && a1.distance(&b0) < 1e-12);
    }

    #[test]
    fn late_burst_changes_sign_on_reversal_and_a_click_also_fires() {
        let signal = |i| if i >= 1200 { tone(i, 2500) } else { 0 };
        let a = observe(signal);
        let b = observe(|i| 2 * signal(1599 - i));
        assert!(a.transition.is_none() && a.nucleus.is_none());
        assert_eq!(a.release.unwrap().late_excess, 1.);
        assert_eq!(b.release.unwrap().late_excess, -1.);
        let click = observe(|i| if i == 1321 { 32000 } else { 0 })
            .release
            .unwrap();
        assert_eq!(click.late_excess, 1.);
        assert_eq!(click.peak_step_sample, 1321);
    }

    #[test]
    fn no_evidence_from_constants_short_spans_or_a_neighbour() {
        for dc in [0, 1234] {
            let a = observe(|_| dc);
            assert!(a.nucleus.is_none() && a.transition.is_none() && a.release.is_none());
        }
        assert!(observe(|i| tone(i, 6000)).nucleus.is_none());
        let wav = tone_wav(16000, 1600, |i| if i < 620 { 0 } else { tone(i, 1000) });
        let ear = hear_wav(&wav).unwrap();
        assert!(ear.landmarks(0, 620).unwrap().nucleus.is_none());
        let short = ear.landmarks(650, 680).unwrap();
        assert!(short.release.is_none() && short.nucleus.is_none());
        assert!(ear.landmarks(660, 979).unwrap().nucleus.is_none());
        assert!(ear.landmarks(660, 980).unwrap().nucleus.is_some());
        assert!(ear.landmarks(660, 1299).unwrap().transition.is_none());
        assert!(ear.landmarks(660, 1300).unwrap().transition.is_some());
        assert!(ear.landmarks(1, 0).is_err() && ear.landmarks(0, u32::MAX).is_err());
    }

    #[test]
    fn labels_do_not_supply_evidence_or_override_the_pcm_binding() {
        let wav = tone_wav(16000, 1600, |i| tone(i, 700));
        let a = analyze_wav(&wav).unwrap();
        let h = hear_wav(&wav).unwrap();
        let other = hear_wav(&tone_wav(16000, 1600, |i| tone(i, 900))).unwrap();
        for label in ["a", "sil"] {
            let p = BoundPartition::new(
                &a,
                a.binding(),
                vec![PhoneSpan {
                    first: 0,
                    end: 1600,
                    phone: label.to_owned(),
                    concurrent_glide: None,
                }],
                LabelProvenance::CallerBoundUnverified,
            )
            .unwrap();
            let l = h.articulation(&p).unwrap();
            assert!(l[0].nucleus.is_some());
            assert!(other.articulation(&p).is_err());
        }
    }
}
