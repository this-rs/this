//! Sample-clock release of labial and dorsal stops. A reduced model,
//! not a calibration of the actor's airways.
use super::*;
use crate::tract::Mode;
pub(super) fn active(p: &str) -> bool {
    matches!(p, "p" | "k")
}

#[derive(Clone, Copy)]
pub(super) struct Opening {
    start: usize,
    pub(super) open: usize,
    pub(super) end: usize,
    pub(super) hz: f32,
    pub(super) width: f32,
    delay: f64,
}

impl Drive<'_> {
    /// Couple /p/ and /k/ turbulence to the effective outlet on the sample clock.
    /// No change to the recorded gesture times or to the duration of the plan.
    /// Other sounds, including /t/, retain the selected tract response.
    /// The release is measured on the resulting PCM by the selection loop.
    pub fn with_outlet(mut self) -> Self {
        self.outlets = self
            .plan
            .spans
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                if !active(s.phone) {
                    return None;
                }
                let next = self.plan.spans.get(i + 1);
                let stop = s.end as usize;
                let start = (s.first..s.end)
                    .find(|&n| crate::tract::release(s, n).1 > 0.)
                    .unwrap_or(s.end) as usize;
                // Limit carry to the first half of the neighbour. Don't cross
                // rests or process two release windows on top of each other.
                let end = next
                    .filter(|p| p.phone != "sil")
                    .map_or(stop, |p| stop + (p.len() as usize / 2).min(1544));
                let open = (start..end)
                    .find(|&n| self.frames[n].1.aperture_m2 > 0.)
                    .unwrap_or(end);
                let pose = self.frames[open.min(stop - 1)].0;
                let f2 = next
                    .and_then(|p| crate::tract::target(p.phone).ok())
                    .map_or(1650., |p| p.poles[1]);
                // Lengthening the front cavity with rounded lips lowers the
                // resonance. Use the neighbouring articulation as a locus,
                // never a token from the text or a waveform template.
                let (hz, width, delay) = if s.phone == "k" {
                    let rounding = pose.rounding.clamp(0., 1.);
                    (
                        (1.45 * f2 + 155. - 350. * rounding).clamp(950., 3550.),
                        430.,
                        0.021 + 0.004 * f64::from(rounding),
                    )
                } else {
                    (950., 1250., 0.018)
                };
                let scale = self.plan.identity.tract_scale;
                Some(Opening {
                    start,
                    open,
                    end,
                    hz: hz / scale,
                    width: width / scale,
                    delay,
                })
            })
            .collect();
        self
    }
    pub(super) fn radiate_outlets(&self, profiles: &[Profile], pcm: &mut [f64]) {
        let seed = self.turbulence_seed();
        for (i, o) in self.outlets.iter().enumerate() {
            let Some(o) = o else { continue };
            let mut rng = seed.wrapping_add(o.start as u32).max(1);
            let mut mode = Mode::default();
            let mut last = 0.;
            // Relative gains and decay in seconds. Provisional population
            // controls for the 0–8 and 8–16 ms bands after opening.
            let (gain, decay) = if self.plan.spans[i].phone == "p" {
                (0.17, 0.015)
            } else {
                (0.36, 0.009)
            };
            let strength = gain * (700. / o.width as f64).sqrt() * profiles[i].breath.sqrt() / 1.6;
            for (n, x) in pcm.iter_mut().enumerate().take(o.end).skip(o.start) {
                let time = (n as f64 - o.open as f64) / SR;
                let frame = self.frames[n].1;
                let gate = ease((time - o.delay + 0.006) / 0.013);
                let tail = ease((o.end - n - 1) as f64 / 220.);
                let hold = ease((n - o.start) as f64 / 100.);
                *x *= 1. - (1. - gate) * tail * hold;
                // The glottal supply is an upper bound. An occluded lip ellipse
                // cannot transmit the jet, even with nonzero flow upstream.
                let cap = frame.aperture_m2 * (2. * frame.pressure_pa / 1.2).sqrt();
                let flow = frame.flow_m3_s.min(cap);
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                let noise = rng as f32 / 2147483648. - 1.;
                let excitation = noise * (flow / 0.00015).clamp(0., 1.4).sqrt();
                let jet = mode.band(excitation - last, o.hz, o.width);
                last = excitation;
                let release = ease(time / 0.0015) * (-time.max(0.) / decay).exp();
                *x += strength * tail * release * self.plan.intent.intensity as f64 * jet as f64;
            }
        }
    }
}
