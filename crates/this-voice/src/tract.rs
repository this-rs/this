use super::{Error, Plan, RATE};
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
    poles: [f32; 3],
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
struct Mode {
    re: f32,
    im: f32,
}
impl Mode {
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
}
impl<'a> Source<'a> {
    pub(super) fn new(plan: &'a Plan<'a>) -> Self {
        Self {
            plan,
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
        }
    }
    pub fn position(&self) -> u32 {
        self.n
    }
    fn local(&self, i: usize) -> Target {
        let p = self.plan.spans[i];
        let mut t = target(p.phone).expect("plan validated");
        let pos = (self.n as f32 - p.first as f32) / p.len() as f32;
        if p.phone == "wa" {
            t = target("w").unwrap().blend(t, ease((pos - 0.1) / 0.55));
        }
        if t.stop > 0. {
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
        let x = self.n as u64 * self.plan.intent.rate_milli as u64;
        let k = (x / 1000) as usize;
        let last = self.plan.dry.len() - 1;
        lerp(
            self.plan.dry[k.min(last)] as f32,
            self.plan.dry[(k + 1).min(last)] as f32,
            (x % 1000) as f32 / 1000.,
        ) / 32768.
    }
    pub fn step(&mut self, geometry: Geometry) -> Result<Sample, Error> {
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
        self.phase = (self.phase + pitch / RATE as f32).fract();
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        let noise = self.rng as f32 / 2147483648. - 1.;
        let jaw = geometry.jaw.clamp(0., 1.);
        let lip = geometry.rounding.clamp(0., 1.);
        let dorsum = geometry.back.clamp(0., 1.);
        let blade = geometry.blade.clamp(0., 1.);
        let tip = geometry.tip.clamp(0., 1.);
        let aperture = PI * 0.25 * geometry.width_m * geometry.gap_m.max(0.);
        let oral = (aperture / 0.00015).clamp(0., 1.);
        // Lung reservoir and pressure equalisation through oral / nasal exits.
        let effort = 690. * (1. + 0.55 * intent.projection + 0.18 * intent.arousal) * t.level;
        self.pressure += (effort - self.pressure) * 0.002;
        let closure = t.stop.max((1. - oral) * (1. - t.nasal) * 0.5);
        self.back_pressure += (self.pressure * closure - self.back_pressure) * 0.006;
        let delta = (self.pressure - self.back_pressure).max(0.);
        let voice = if intent.whisper { 0. } else { t.voice };
        let glottis = if self.phase < 0.44 {
            0.5 - 0.5 * (PI * self.phase / 0.44).cos()
        } else if self.phase < 0.65 {
            0.5 + 0.5 * (PI * (self.phase - 0.44) / 0.21).cos()
        } else {
            0.
        };
        let area = 1.2e-5 * (voice * glottis + (1. - voice) * 0.57 + 0.035);
        let flow = area * (2. * delta / 1.2).sqrt();
        let glottal = (flow - self.previous_flow) * 1e5;
        self.previous_flow = flow;
        // N8 remains the broadband source. Loss and first difference model a
        // damped incident wave and its radiation, with a separate unvoiced jet.
        let dry = self.excitation();
        self.damped += 0.48 * (dry - self.damped);
        let residual = self.damped - self.previous_dry;
        self.previous_dry = self.damped;
        let air = (delta / 690.).sqrt();
        let breath = if intent.whisper {
            0.85
        } else {
            0.024 + 0.03 * intent.projection
        };
        let drive = glottal
            + air * breath * noise
            + if intent.whisper {
                0.
            } else {
                self.damped * 0.95
            };
        let stretch = (1. + 0.04 * lip) * id.tract_scale;
        let [a, b, c] = t.poles;
        let f1 = self.modes[0].step(drive, a * (0.96 + 0.16 * jaw + 0.04 * oral) / stretch, 100.);
        let f2 = self.modes[1].step(
            drive,
            b * (1. + 0.04 * blade - 0.035 * dorsum - 0.045 * lip) / stretch,
            135.,
        );
        let f3 = self.modes[2].step(drive, c * (1. + 0.025 * tip) / stretch, 180.);
        let nasal = self.modes[3].step(drive, 275. / stretch, 105.);
        let jet = self.modes[4].step(noise * air + 1.6 * residual, t.jet_hz / stretch, 1450.);
        let radiation = (0.68 + 0.32 * oral) * (1. - 0.87 * t.stop);
        let body = (1. - 0.68 * t.nasal) * radiation * (1.28 * f1 + 1.03 * f2 + 0.75 * f3)
            + 1.4 * t.nasal * nasal;
        let turbulence = t.friction * (0.62 * jet + 0.13 * air * noise + 0.55 * residual);
        let direct = if intent.whisper {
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
            aperture_m2: aperture,
        })
    }
}
