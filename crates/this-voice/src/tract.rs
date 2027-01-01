use super::{Branch, Error, Plan, RATE};
use std::f32::consts::{PI, TAU};

/// Linear observations of the caller's articulator, in metres and native rig
/// weights. Signed lip overlap stays observable and is not an acoustic area.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub gap_m: f32,
    pub width_m: f32,
    pub jaw: f32,
    pub rounding: f32,
    pub tip: f32,
    pub blade: f32,
    pub back: f32,
}
impl Geometry {
    fn valid(self) -> bool {
        (-0.03..=0.1).contains(&self.gap_m)
            && (0.0..=0.12).contains(&self.width_m)
            && [self.jaw, self.rounding, self.tip, self.blade, self.back]
                .iter()
                .all(|x| (-4.0..=4.0).contains(x))
    }
}

/// Measurements inside a reduced, uncalibrated source/filter model. Output
/// amplitude is digital. Pressure and flow are simulated, not microphone data.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub pcm: f32,
    pub pressure_pa: f32,
    pub flow_m3_s: f32,
    pub f0_hz: f32,
    pub velum: f32,
    pub aperture_m2: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Target {
    pub(super) poles: [f32; 3],
    voice: f32,
    nasal: f32,
    friction: f32,
    jet_hz: f32,
    stop: f32,
    level: f32,
}
fn lerp(a: f32, b: f32, x: f32) -> f32 {
    a + (b - a) * x
}
fn ease(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
impl Target {
    fn blend(self, b: Self, x: f32) -> Self {
        Self {
            poles: std::array::from_fn(|i| lerp(self.poles[i], b.poles[i], x)),
            voice: lerp(self.voice, b.voice, x),
            nasal: lerp(self.nasal, b.nasal, x),
            friction: lerp(self.friction, b.friction, x),
            jet_hz: lerp(self.jet_hz, b.jet_hz, x),
            stop: lerp(self.stop, b.stop, x),
            level: lerp(self.level, b.level, x),
        }
    }
}

/// Phase, opening and jet envelope on the tract's sample clock.
pub(super) fn release(p: super::Span<'_>, n: u32) -> (f32, f32, f32) {
    let len = p.len() as f32;
    let duration = (0.020 * RATE as f32).min(0.42 * len);
    let x = 1. + (n as f32 - p.end as f32) / duration;
    let opening = ease(x / 0.19);
    (x, opening, 1.25 * opening * (1. - ease((x - 0.16) / 0.84)))
}

// Provisional French acoustic anchors, in Hz, not learned speaker parameters.
// The trajectory depends on the rig and neighbours even inside a phone.
pub(super) fn target(p: &str) -> Result<Target, Error> {
    let mut t = Target {
        poles: [500., 1580., 2700.],
        voice: 1.,
        nasal: 0.,
        friction: 0.,
        jet_hz: 3800.,
        stop: 0.,
        level: 1.,
    };
    t.poles = match p {
        "sil" => {
            t.voice = 0.;
            t.level = 0.;
            t.poles
        }
        "a" | "wa" => [820., 1450., 2930.],
        "i" | "j" => [300., 2460., 3190.],
        "e" => [405., 2270., 3020.],
        "ɛ" => [595., 2010., 2920.],
        "u" | "w" => [335., 840., 2360.],
        "o" => [430., 890., 2590.],
        "ɔ" => [605., 1070., 2640.],
        "y" | "ɥ" => [325., 1870., 2240.],
        "ø" => [415., 1660., 2260.],
        "œ" => [560., 1570., 2390.],
        "ə" => [495., 1630., 2480.],
        "ɑ̃" => {
            t.nasal = 0.57;
            [700., 1160., 2740.]
        }
        "ɔ̃" => {
            t.nasal = 0.65;
            [475., 955., 2600.]
        }
        "ɛ̃" => {
            t.nasal = 0.54;
            [650., 1850., 2890.]
        }
        "œ̃" => {
            t.nasal = 0.6;
            [550., 1400., 2480.]
        }
        "m" | "n" | "ŋ" | "ɲ" => {
            t.nasal = 1.;
            t.level = 0.71;
            [290., if p == "m" { 1070. } else { 1820. }, 2600.]
        }
        "l" => {
            t.level = 0.77;
            [405., 1510., 2830.]
        }
        "ʁ" => {
            t.friction = 0.37;
            t.jet_hz = 1560.;
            t.level = 0.66;
            [480., 1290., 2150.]
        }
        "p" | "b" | "k" | "ɡ" | "g" | "t" | "d" => {
            t.stop = 1.;
            t.voice = if matches!(p, "b" | "d" | "ɡ" | "g") {
                0.6
            } else {
                0.
            };
            t.jet_hz = match p {
                "p" | "b" => 1250.,
                "k" | "ɡ" | "g" => 2550.,
                _ => 4350.,
            };
            t.poles
        }
        "s" | "z" | "ʃ" | "ʒ" | "f" | "v" => {
            t.voice = if matches!(p, "z" | "ʒ" | "v") {
                0.52
            } else {
                0.
            };
            (t.friction, t.jet_hz) = match p {
                "s" | "z" => (1., 6600.),
                "ʃ" | "ʒ" => (0.95, 3400.),
                _ => (0.5, 4900.),
            };
            [360., 1760., 2960.]
        }
        _ => return Err(Error::Unsupported),
    };
    Ok(t)
}

#[derive(Default, Clone, Copy)]
pub(super) struct Mode {
    re: f32,
    im: f32,
}
impl Mode {
    // At fixed coefficients the imaginary state has a numerator
    // r (1-r) sin(theta) z^-1. Normalize its DC response to unity.
    fn cavity(&mut self, input: f32, hz: f32, bw: f32) -> f32 {
        let theta = TAU * hz / RATE as f32;
        let r = (-PI * bw / RATE as f32).exp();
        let dc = (1. - r).powi(2) + 4. * r * (0.5 * theta).sin().powi(2);
        self.step(input, hz, bw);
        self.im * dc / (r * (1. - r) * theta.sin())
    }
    // Imaginary part of a damped rotation driven by a first difference.
    // The difference gives a DC zero. Calibrate at the current pole rather
    // than boosting all high-frequency content, including the dry residual.
    pub(super) fn band(&mut self, difference: f32, hz: f32, bandwidth: f32) -> f32 {
        self.step(difference, hz, bandwidth);
        self.im * (RATE as f32 / (TAU * hz)) * 2.
    }
    // Complex rotation followed by passive exponential loss. A moving pole
    // changes angle, not the norm of the homogeneous state.
    fn step(&mut self, drive: f32, hz: f32, bandwidth: f32) -> f32 {
        let (sin, cos) = (TAU * hz / RATE as f32).sin_cos();
        let r = (-PI * bandwidth / RATE as f32).exp();
        let re = r * (self.re * cos - self.im * sin) + (1. - r) * drive;
        self.im = r * (self.re * sin + self.im * cos);
        self.re = re;
        re
    }
}

/// A cursor advances exactly once per accepted geometry frame. A callback
/// boundary never resets phase, pressure, random sequence or acoustic memory.
pub struct Source<'a> {
    plan: &'a Plan<'a>,
    branch: Branch,
    n: u32,
    i: usize,
    phase: f32,
    pressure: f32,
    back_pressure: f32,
    previous_flow: f32,
    rng: u32,
    modes: [Mode; 5],
    previous_dry: f32,
    damped: f32,
    previous_drive: f32,
    previous_noise: f32,
    upper: Mode,
    pub(crate) carry: f32,
    pub(crate) stop_carry: f32,
    pub(crate) breathing: Option<crate::physiology::Breathing>,
}
impl<'a> Source<'a> {
    pub(super) fn new(plan: &'a Plan<'a>, branch: Branch) -> Self {
        Self {
            plan,
            branch,
            n: 0,
            i: 0,
            phase: 0.,
            pressure: 0.,
            back_pressure: 0.,
            previous_flow: 0.,
            rng: plan.identity.seed,
            modes: [Mode::default(); 5],
            previous_dry: 0.,
            damped: 0.,
            previous_drive: 0.,
            previous_noise: 0.,
            upper: Mode::default(),
            breathing: None,
            carry: 0.,
            stop_carry: 0.,
        }
    }
    pub fn position(&self) -> u32 {
        self.n
    }
    fn local(&self, i: usize) -> Target {
        let p = self.plan.spans[i];
        let mut t = target(p.phone).expect("plan validated");
        let pos = (self.n as f32 - p.first as f32) / p.len() as f32;
        // A voiceless obstruent can keep the folds apart into a
        // following uvular fricative. Restore adduction continuously
        // during release. The common trajectory still mixes neighbours.
        if (self.carry > 0. || self.stop_carry > 0.)
            && p.phone == "ʁ"
            && i > 0
            && matches!(
                self.plan.spans[i - 1].phone,
                "f" | "s" | "ʃ" | "p" | "t" | "k"
            )
        {
            let carry = if matches!(self.plan.spans[i - 1].phone, "p" | "t" | "k") {
                self.stop_carry.max(self.carry)
            } else {
                self.carry
            };
            let open = carry * (1. - ease((pos - 0.44) / 0.61));
            t.voice *= 1. - open;
            t.friction += 0.19 * open;
        }
        if p.phone == "wa" {
            t = target("w").unwrap().blend(t, ease((pos - 0.1) / 0.55));
        }
        if self.branch == Branch::Constriction {
            // The constriction place determines the departing formant locus.
            t.poles = match p.phone {
                "p" | "b" | "m" => [285., 965., 2460.],
                "k" | "g" | "ɡ" => [305., 2160., 2550.],
                "t" | "d" | "n" => [300., 1850., 2940.],
                "f" | "v" => [350., 1240., 2490.],
                _ => t.poles,
            };
        }
        if t.stop > 0.
            && matches!(
                self.branch,
                Branch::Release | Branch::Cascade | Branch::Constriction
            )
        {
            // A short release in physical time. Short plosives still need
            // a hold. Blend into the following posture before phonation.
            let (x, opening, jet) = release(p, self.n);
            t.stop = 1. - opening;
            t.friction = jet;
            if let Some(after) = self.plan.spans.get(i + 1) {
                let next = target(after.phone).expect("plan validated");
                if next.stop == 0. && next.voice > 0. && self.branch != Branch::Constriction {
                    t.poles = std::array::from_fn(|k| lerp(t.poles[k], next.poles[k], ease(x)));
                }
            }
        } else if t.stop > 0. {
            // Build oral pressure during the hold and release before the next nucleus.
            let opening = ease((pos - 0.68) / 0.20);
            t.stop = 1. - opening;
            t.friction = opening * (1. - ease((pos - 0.86) / 0.14)) * 0.9;
        }
        if p.stress {
            t.level *= 1.1
        }
        t
    }
    fn trajectory(&self) -> Target {
        for j in [self.i.checked_sub(1), Some(self.i)].into_iter().flatten() {
            if let Some(&w) = self.plan.widths.get(j) {
                let edge = self.plan.spans[j].end;
                if w > 0 && self.n.abs_diff(edge) < w {
                    let x = (self.n + w - edge) as f32 / (2 * w) as f32;
                    return self.local(j).blend(self.local(j + 1), ease(x));
                }
            }
        }
        self.local(self.i)
    }
    fn excitation(&self) -> f32 {
        let dry = self.plan.dry.expect("validated coupled branch");
        let x = self.n as u64 * self.plan.intent.rate_milli as u64;
        let k = (x / 1000) as usize;
        let last = dry.len() - 1;
        lerp(
            dry[k.min(last)] as f32,
            dry[(k + 1).min(last)] as f32,
            (x % 1000) as f32 / 1000.,
        ) / 32768.
    }
    pub fn step(&mut self, geometry: Geometry) -> Result<Sample, Error> {
        self.advance(geometry, None, None)
    }
    // Last completed aerodynamic step, used by the next tension update.
    pub(super) fn transglottal_pa(&self) -> f64 {
        self.breathing.as_ref().map_or_else(
            || f64::from((self.pressure - self.back_pressure).max(0.)),
            |b| b.state.transglottal_pa,
        )
    }
    pub(super) fn phase(&self) -> f32 {
        self.phase
    }
    pub(super) fn advance(
        &mut self,
        geometry: Geometry,
        contour: Option<f32>,
        contact: Option<(f32, f32)>,
    ) -> Result<Sample, Error> {
        if self.n >= self.plan.samples() {
            return Err(Error::Clock);
        }
        if !geometry.valid() {
            return Err(Error::Geometry);
        }
        if self.n >= self.plan.spans[self.i].end {
            self.i += 1
        }
        let t = self.trajectory();
        let resonant = matches!(self.branch, Branch::Resonances | Branch::Release);
        let local = self.branch == Branch::Constriction;
        let cascade = self.branch == Branch::Cascade || local;
        let intent = self.plan.intent;
        let id = self.plan.identity;
        let s = self.plan.spans[self.i];
        let x = self.n as f32 / self.plan.samples() as f32;
        let stress = ease(((t.level - 1.) * 10.).max(0.));
        let pitch = id.pitch_hz
            * (1.065 - 0.16 * x
                + 0.07 * stress
                + 0.13 * intent.arousal
                + 0.04 * intent.projection
                + 0.023 * (TAU * x * 2.35).sin()
                + if intent.question {
                    0.33 * ease((x - 0.73) / 0.25)
                } else {
                    0.
                });
        let pitch = contour.unwrap_or(pitch);
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        let noise = self.rng as f32 / 2147483648. - 1.;
        let pitch = self
            .breathing
            .as_mut()
            .map_or(pitch, |b| b.frequency(pitch, noise));
        let vibrating = self.breathing.as_ref().is_some_and(|b| b.folds.is_some());
        if !vibrating {
            self.phase = (self.phase + pitch / RATE as f32).fract();
        }
        let jaw = geometry.jaw.clamp(0., 1.);
        let lip = geometry.rounding.clamp(0., 1.);
        let dorsum = geometry.back.clamp(0., 1.);
        let blade = geometry.blade.clamp(0., 1.);
        let tip = geometry.tip.clamp(0., 1.);
        let aperture = PI * 0.25 * geometry.width_m * geometry.gap_m.max(0.);
        // The lip ellipse alone is wide even with a tongue contact.
        // Internal area is an uncalibrated proxy in series with the lips.
        let passage = if local {
            let contact = tip.max(blade).max(dorsum);
            let narrowing = (t.friction * 0.64 + 0.36 * contact).min(1.).max(t.stop);
            let internal = 0.00045 * (1. - narrowing).powi(2);
            aperture * internal / (aperture + internal).max(1e-12)
        } else {
            aperture
        };
        let oral = (passage / 0.00015).clamp(0., 1.);
        // Lung reservoir and pressure equalisation through oral / nasal exits.
        let effort = 690. * (1. + 0.55 * intent.projection + 0.18 * intent.arousal) * t.level;
        let effort = self.breathing.as_ref().map_or(effort, |b| b.effort(effort));
        self.pressure += (effort - self.pressure) * 0.002;
        let closure = t.stop.max((1. - oral) * (1. - t.nasal) * 0.5);
        self.back_pressure += (self.pressure * closure - self.back_pressure) * 0.006;
        let delta = (self.pressure - self.back_pressure).max(0.);
        let voice = if intent.whisper { 0. } else { t.voice };
        let return_time = if local {
            0.061 + 0.016 * (1. - stress)
        } else if cascade {
            0.083
        } else if resonant {
            0.065
        } else {
            0.21
        };
        let (opening, return_time) = if let Some((fall, amount)) = contact {
            (
                lerp(0.44, 0.475 - 0.5 * fall, amount),
                lerp(return_time, fall, amount),
            )
        } else {
            (0.44, return_time)
        };
        let glottis = if vibrating {
            0.
        } else if self.phase < opening {
            0.5 - 0.5 * (PI * self.phase / opening).cos()
        } else if self.phase < opening + return_time {
            0.5 + 0.5 * (PI * (self.phase - opening) / return_time).cos()
        } else {
            0.
        };
        let area = 1.2e-5 * (voice * glottis + (1. - voice) * 0.57 + 0.035);
        let flow = if let Some(b) = &mut self.breathing {
            if let Some((branch, scale)) = &mut b.oral {
                branch.tune(
                    f64::from(passage),
                    f64::from(jaw),
                    f64::from(t.nasal),
                    *scale,
                );
            }
            let rest = s.phone == "sil";
            b.advance(
                delta,
                pitch,
                voice,
                glottis,
                rest,
                rest && s.len() >= RATE / 4,
            )
        } else {
            area * (2. * delta / 1.2).sqrt()
        };
        let glottal = (flow - self.previous_flow) * 1e5;
        self.previous_flow = flow;
        if contour.is_some() {
            self.n += 1;
            return Ok(Sample {
                pcm: 0.,
                pressure_pa: self
                    .breathing
                    .as_ref()
                    .map_or(self.pressure, |b| b.pressure(self.pressure, delta)),
                flow_m3_s: flow,
                f0_hz: if let Some(f) = self.breathing.as_ref().and_then(|b| b.folds.as_ref()) {
                    f.state
                        .period
                        .map_or(0., |period| (f64::from(RATE) / period) as f32)
                } else if voice > 0.1
                    && self
                        .breathing
                        .as_ref()
                        .is_none_or(|b| b.state.oscillation > 0.01)
                {
                    pitch
                } else {
                    0.
                },
                velum: t.nasal,
                aperture_m2: passage,
            });
        }
        // Disable all audio paths from N8 together in gesture-only runs.
        let dry = if self.branch.uses_pcm() {
            self.excitation()
        } else {
            0.
        };
        self.damped += 0.48 * (dry - self.damped);
        let residual = if self.branch == Branch::WithoutJetResidual {
            0.
        } else {
            self.damped - self.previous_dry
        };
        self.previous_dry = self.damped;
        let air = (delta / 690.).sqrt();
        let breath = if intent.whisper {
            0.85
        } else {
            0.024 + 0.03 * intent.projection
        };
        let drive = glottal
            + air * breath * noise
            + if intent.whisper || self.branch == Branch::WithoutDrive {
                0.
            } else {
                self.damped * 0.95
            };
        let stretch = (1. + 0.04 * lip) * id.tract_scale;
        let [a, b, c] = t.poles;
        let frequencies = [
            a * (0.96 + 0.16 * jaw + 0.04 * oral) / stretch,
            b * (1. + 0.04 * blade - 0.035 * dorsum - 0.045 * lip) / stretch,
            c * (1. + 0.025 * tip) / stretch,
            275. / stretch,
        ];
        let diff = drive - self.previous_drive;
        self.previous_drive = drive;
        let mut incident = drive;
        let [f1, f2, f3, nasal] = std::array::from_fn(|k| {
            if cascade {
                if k == 3 {
                    return self.modes[k].cavity(drive, frequencies[k], 105.);
                }
                incident = self.modes[k].cavity(incident, frequencies[k], [100., 125., 175.][k]);
                return incident;
            }
            if resonant {
                self.modes[k].band(diff, frequencies[k], [82., 105., 148., 96.][k])
            } else {
                self.modes[k].step(drive, frequencies[k], [100., 135., 180., 105.][k])
            }
        });
        let jet = if local {
            self.modes[4].band(
                (noise - self.previous_noise) * air,
                t.jet_hz / stretch,
                1550.,
            )
        } else {
            self.modes[4].step(noise * air + 1.6 * residual, t.jet_hz / stretch, 1450.)
        };
        let radiation = (0.68 + 0.32 * oral) * (1. - 0.87 * t.stop);
        let body = if cascade {
            let out = self.upper.cavity(f3, 3990. / stretch, 280.);
            let coupling = t.nasal * 0.84;
            let efficiency = 0.075 * (470. / frequencies[0]).powf(1.37);
            if local {
                let transmission = (0.54 + 0.46 * oral) * (1. - 0.98 * t.stop);
                (1. - coupling) * transmission * efficiency * out + 0.124 * coupling * nasal
            } else {
                (1. - coupling) * radiation * efficiency * out + 0.094 * coupling * nasal
            }
        } else if resonant {
            // Parallel resonances alternate phase across the pass bands.
            let oral_drive = 0.78 * f1 - 0.56 * f2 + 0.37 * f3;
            (1. - 0.85 * t.nasal) * radiation * oral_drive + 0.43 * t.nasal * nasal
        } else {
            (1. - 0.68 * t.nasal) * radiation * (1.28 * f1 + 1.03 * f2 + 0.75 * f3)
                + 1.4 * t.nasal * nasal
        };
        let turbulence = if local {
            t.friction * (0.42 * jet + 0.010 * air * noise)
        } else if cascade {
            t.friction * (0.32 * jet + 0.01 * air * (noise - self.previous_noise))
        } else if self.branch == Branch::Release {
            t.friction * (0.84 * jet + 0.023 * air * (noise - self.previous_noise))
        } else {
            t.friction * (0.62 * jet + 0.13 * air * noise + 0.55 * residual)
        };
        self.previous_noise = noise;
        let direct = if intent.whisper || self.branch == Branch::WithoutDirect {
            0.
        } else {
            0.21 * self.damped * radiation
        };
        // Exact zeros for declared rests. Only real rest boundaries have ramps.
        let left = if self.i == 0 || self.plan.spans[self.i - 1].phone == "sil" {
            ease((self.n - s.first) as f32 / 200.)
        } else {
            1.
        };
        let right =
            if self.i + 1 == self.plan.spans.len() || self.plan.spans[self.i + 1].phone == "sil" {
                ease((s.end - 1 - self.n) as f32 / 200.)
            } else {
                1.
            };
        let pcm = if s.phone == "sil" {
            0.
        } else {
            intent.intensity * left * right * (body + direct + turbulence)
        };
        self.n += 1;
        if !pcm.is_finite() || pcm.abs() >= 32766. / 32768. {
            return Err(Error::Signal);
        }
        Ok(Sample {
            pcm,
            pressure_pa: self.pressure,
            flow_m3_s: flow,
            f0_hz: if voice > 0.1 { pitch } else { 0. },
            velum: t.nasal,
            aperture_m2: passage,
        })
    }
}
