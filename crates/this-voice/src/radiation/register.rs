//! Breath-group control before the laryngeal muscle. Exploratory commands in semitones.
use super::{Error, Phrasing, Plan, SR, SourceMotion, ease, feedback, mix};

/// Optional coordination of the folds, air and tract. Each amount is in [0,1].
#[derive(Clone, Copy, Default, Debug)]
pub struct Register {
    pub motion: SourceMotion,
    /// Replace repeated syllable commands by overlapping group gestures.
    pub inflection: f64,
    /// Reduce repeated attacks and support the last vowel to its release.
    pub support: f64,
    /// Reduce excess attenuation of incoherent upper-band radiation.
    pub radiation: f64,
    /// Adapt the fold closing interval to laryngeal load and tension.
    pub compliance: f64,
}
impl Register {
    pub(super) fn validate(self) -> Result<Self, Error> {
        self.motion.validate()?;
        if [
            self.inflection,
            self.support,
            self.radiation,
            self.compliance,
        ]
        .iter()
        .all(|v| (0. ..=1.).contains(v))
        {
            Ok(self)
        } else {
            Err(Error::Control)
        }
    }
}

struct Accent {
    peak: f64,
    width: f64,
    range: f64,
}
impl Accent {
    fn movement(&self, now: f64) -> f64 {
        // A wider recovery than onset. No oscillator restarts at syllables.
        let dt = now - self.peak;
        let width = if dt < 0. {
            self.width
        } else {
            1.33 * self.width
        };
        let z = dt / width;
        if z.abs() >= 4. {
            return 0.;
        }
        self.range
            * ((-z * z).exp() - 0.32 * (-((dt + 1.55 * self.width) / self.width).powi(2)).exp())
    }
}

/// Work in log frequency, preserving the planned clock, the subsequent
/// response time and the pressure feedback of the larynx.
pub(super) fn direct(plan: &Plan<'_>, style: Option<Phrasing>, pitch: &mut [f32], amount: f64) {
    if amount == 0. || plan.intent.whisper {
        return;
    }
    let mut at = 0;
    while at < plan.spans.len() {
        let span = plan.spans[at];
        if span.phone == "sil" {
            at += 1;
            continue;
        }
        let mut stop = at + 1;
        while stop < plan.spans.len()
            && !(plan.spans[stop].phone == "sil" && plan.spans[stop].len() as f64 >= 0.05 * SR)
        {
            stop += 1;
        }
        let group = &plan.spans[at..stop];
        let last = group
            .iter()
            .rev()
            .find(|p| feedback::nucleus(p.phone))
            .unwrap_or(&group[group.len() - 1]);
        let origin = span.first as f64 / SR;
        let end = last.end as f64 / SR - origin;
        let final_group = plan.spans[stop..].iter().all(|p| p.phone == "sil");
        let question = plan.intent.question && final_group;
        let focus = style
            .and_then(|s| s.focus.map(|i| (i, s.strength)))
            .filter(|&(i, _)| (at..stop).contains(&i));
        let mut accents = Vec::new();
        let mut previous = None;
        for (k, s) in group.iter().enumerate() {
            let i = k + at;
            let emph = focus.filter(|(f, _)| i == *f).map_or(0., |(_, w)| w);
            if !(s.stress || emph > 0.) {
                continue;
            }
            let onset = s.first as f64 / SR - origin;
            let duration = s.len() as f64 / SR;
            let centre = onset + duration * 0.5;
            let recovery = previous.map_or(1., |t: f64| ease((centre - t) / 0.48));
            let after = focus.filter(|(f, _)| i > *f).map_or(0., |(_, w)| w);
            let weight = (0.45 + 0.55 * recovery) * (1. - 0.87 * after);
            let range = (4.6 - 1.6 * (centre / end).min(1.)) * weight + 3.9 * emph;
            let width = (0.041 + 0.49 * duration + 0.024 * recovery).clamp(0.06, 0.158);
            let peak = centre - 0.014 - 0.10 * after + 0.055 * emph;
            accents.push(Accent { peak, width, range });
            previous = Some(centre);
        }
        let terminal = (0.205 + 0.85 * last.len() as f64 / SR).min(0.45 * end);
        let last_sample = group.last().unwrap().end as usize;
        let base = plan.identity.pitch_hz as f64;
        for (i, p) in pitch[span.first as usize..last_sample]
            .iter_mut()
            .enumerate()
        {
            let t = i as f64 / SR;
            let phase = (t / end).min(1.);
            let mut semitones = 2.4 - 3.1 * phase + 0.76 * ease(t / 0.115);
            for a in &accents {
                semitones += a.movement(t);
            }
            if let Some((j, weight)) = focus {
                let release = plan.spans[j].end as f64 / SR - origin;
                semitones -= 4.6 * weight * ease((t - release + 0.035) / 0.28);
            }
            let landing = if question {
                6.7
            } else if final_group {
                -6.1
            } else {
                0.65
            };
            semitones = mix(semitones, landing, ease(1. - (end - t) / terminal));
            let ratio = 2f64.powf(semitones / 12.)
                + 0.13 * f64::from(plan.intent.arousal)
                + 0.04 * f64::from(plan.intent.projection);
            let target = base * ratio.clamp(0.61, 1.65);
            *p = mix(f64::from(*p).ln(), target.ln(), amount).exp() as f32;
        }
        at = stop;
    }
}

// The pressure on the preceding sample drives a slow change in adduction.
// The closure midpoint remains on the original phase clock (0.475 cycle).
// Adjust only in the first tenth of a cycle, before the closing stroke.
pub(super) struct Contact {
    drive: f64,
    fall: f32,
}
impl Default for Contact {
    fn default() -> Self {
        Self {
            drive: 0.7,
            fall: 0.16,
        }
    }
}
impl Contact {
    pub fn step(&mut self, pa: f64, hz: f64, phase: f32) -> f32 {
        let drive = (pa / 740.).clamp(0., 1.4);
        self.drive += (drive - self.drive) * (1. - (-1. / (SR * 0.016)).exp());
        // Longer return under reduced collision pressure. Keep a fixed
        // physical component of the time constant across pitch changes.
        if phase < 0.1 {
            self.fall =
                (0.105 + 0.00027 * hz + 0.09 * (1. - self.drive)).clamp(0.115, 0.245) as f32;
        }
        self.fall
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortens_under_pressure_and_stays_fixed_during_return() {
        let mut light = Contact::default();
        let mut heavy = Contact::default();
        for n in 0..crate::RATE {
            let phase = (n % 210) as f32 / 210.;
            let held = heavy.fall;
            let a = light.step(275., 206., phase);
            let b = heavy.step(960., 206., phase);
            assert!((0.115..=0.245).contains(&a) && a >= b);
            if phase >= 0.1 {
                assert_eq!(held, b);
            }
        }
        assert!(light.fall - heavy.fall > 0.065);
        assert!(heavy.step(960., 310., 0.) > heavy.step(960., 130., 0.));
    }
}

/// A bounded lead of the longitudinal command before the laryngeal
/// muscle. A sustained command loses the lead as the two estimates agree.
/// The pulse period is still measured from the vibrating tissue.
pub(super) fn lead(pitch: &mut [f32], amount: f64) {
    if amount == 0. || pitch.is_empty() {
        return;
    }
    let mut fast = f64::from(pitch[0]).ln();
    let mut slow = fast;
    let a = 1. - (-1. / (SR * 0.014)).exp();
    let b = 1. - (-1. / (SR * 0.063)).exp();
    for x in pitch {
        let l = f64::from(*x).ln();
        fast += a * (l - fast);
        slow += b * (l - slow);
        let shift = amount * 0.095 * ((fast - slow) / 0.12).tanh();
        *x = (l + shift).exp() as f32;
    }
}

#[test]
fn longitudinal_lead_decays_and_is_bounded() {
    let mut x = vec![200.; super::RATE as usize];
    x[1000..].fill(260.);
    let original = x.clone();
    lead(&mut x, 0.);
    assert_eq!(x, original);
    lead(&mut x, 1.);
    assert!(x[2000] > 260.);
    assert_eq!(x.last(), Some(&260.));
    assert!(
        x.iter()
            .zip(original)
            .all(|(&x, y)| (x / y).ln().abs() <= 0.09501)
    );
}
