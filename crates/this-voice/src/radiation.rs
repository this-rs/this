//! Experimental pressure-driven pulse and turbulence response on a shared PCM clock.
use super::{Branch, Error, Geometry, Plan, RATE, Sample};
use crate::physiology::{Body, Breathing, Coupling, Physiology};
use crate::vibration::{Adaptation, FoldState, Folds, Tissue};
use std::f64::consts::TAU;
use this_audio_diagnostics::forward_fft;
mod continuity;
mod motion;
mod register;
pub use motion::SourceMotion;
pub use register::Register;
mod feedback;
mod outlet;
mod resonance;
pub use feedback::{Selection, phonation_target};

const N: usize = 1024;
const H: usize = N / 4;
const B: usize = 160;
const SR: f64 = RATE as f64;
type Anatomy = (Body, Register, Option<(Tissue, Adaptation, Interaction)>);

/// Optional dynamics on the self-excited path. All strengths are unit
/// fractions. The zero profile recovers the historical crossing reference.
#[derive(Clone, Copy, Default, Debug)]
pub struct Interaction {
    /// Fraction of an oral input mode coupled into the pressure solve.
    pub oral: f64,
    /// Abduction carried from a voiceless stop into an adjacent uvular.
    pub stop_carry: f64,
    /// Bounded transient advance of the voluntary tension command.
    pub lead: f64,
    /// Anchor the pulse phase to peak flow declination.
    pub flow_anchor: bool,
}

/// Peak amplitudes dB relative to maximum, in 160 bands of 75 Hz.
/// Onset and offset are signed dB differences from the centre.
/// Level is the separate reference RMS in dBFS.
#[derive(Clone, Debug)]
pub struct Envelope {
    pub db: [f64; B],
    pub level: f64,
    pub onset: [f64; B],
    pub offset: [f64; B],
}
/// Statistics across independent observations. No phase or speech samples.
#[derive(Clone, Debug)]
pub struct Section {
    pub db: [f64; B],
    pub level: f64,
    pub periodicity: f64,
}

/// Five equidistant knots between the two acoustic anchors.
#[derive(Clone, Debug)]
pub struct Diphone {
    pub knots: [Section; 5],
    pub weight: f64,
}

/// Candidate controls. Contrast is a log spectral multiplier, tilt in
/// dB/octave, glide and breath relative, focus in dB at a tract resonance.
#[derive(Clone, Copy, Debug)]
pub struct Profile {
    pub contrast: f64,
    pub tilt: f64,
    pub glide: f64,
    pub breath: f64,
    pub focus: f64,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            contrast: 1.04,
            tilt: 0.65,
            glide: 1.4,
            breath: 2.5,
            focus: 4.,
        }
    }
}
impl Profile {
    fn blend(self, other: Self, x: f64) -> Self {
        Self {
            contrast: mix(self.contrast, other.contrast, x),
            tilt: mix(self.tilt, other.tilt, x),
            glide: mix(self.glide, other.glide, x),
            breath: mix(self.breath, other.breath, x),
            focus: mix(self.focus, other.focus, x),
        }
    }
    fn valid(self) -> bool {
        (0.5..=2.).contains(&self.contrast)
            && (-4.0..=4.).contains(&self.tilt)
            && (0.5..=3.).contains(&self.glide)
            && (0.0..=12.).contains(&self.breath)
            && (0.0..=12.).contains(&self.focus)
    }
}

fn ease(t: f64) -> f64 {
    let x = t.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
fn amp(db: f64) -> f64 {
    10f64.powf(db / 20.)
}
fn db_at(env: &Envelope, hz: f64, phase: f64) -> f64 {
    let x = (hz / 75. - 0.5).clamp(0., 158.9999);
    let value = |k: usize| {
        let delta = if phase < 0. {
            env.onset[k]
        } else {
            env.offset[k]
        };
        env.db[k] + delta * phase.abs()
    };
    mix(value(x as usize), value(x as usize + 1), x.fract())
}
fn stop(p: &str) -> bool {
    matches!(p, "p" | "b" | "k" | "ɡ" | "g" | "t" | "d")
}
fn voiced(p: &str) -> bool {
    !matches!(p, "sil" | "p" | "t" | "k" | "s" | "f" | "ʃ")
}
fn sonorant(p: &str) -> bool {
    voiced(p) && !stop(p) && !fricative(p) && p != "ʁ"
}
fn fricative(p: &str) -> bool {
    matches!(p, "s" | "ʃ" | "z" | "ʒ" | "f" | "v")
}

/// Select at capture time. The same source drives the mechanical trace
/// and all candidate emissions. All models remain experimental.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phonation {
    Original,
    FlowSeparated,
    FlowPulse,
    /// Expand accent contrasts and distinguish stop closure from release.
    AccentedFlow,
    /// Also limit changes of the glottal period on the continuous clock.
    BoundedFlow,
}

impl Phonation {
    fn accented(self) -> bool {
        matches!(self, Self::AccentedFlow | Self::BoundedFlow)
    }
    fn pulse(self) -> bool {
        self == Self::FlowPulse || self.accented()
    }
}

/// Interpretation of the reference envelope in the experimental tract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cavities {
    /// Control intervention, with the velopharyngeal port shut.
    Oral,
    /// Full transfer replaces the analytic focus term.
    Coupled,
    /// Only changes from the unperturbed oral tract modify the reference.
    Relative,
}

/// In-memory physical trace. Capture is once per plan, playback only after
/// selection. No intermediate signal is sent to the device.
pub struct Drive<'a> {
    phonation: Phonation,
    fractional: bool,
    connected: bool,
    glide_tracking: f64,
    release_resonance: f64,
    flow_anchor: bool,
    tract_phase: bool,
    aspiration: bool,
    tract_release: bool,
    cavities: Option<(f64, Cavities)>,
    flow_spectrum: f64,
    outlets: Vec<Option<outlet::Opening>>,

    plan: &'a Plan<'a>,
    frames: Vec<(Geometry, Sample)>,
    closures: Vec<(usize, f64, f64)>,
    body: Vec<Physiology>,
    vibration: Vec<FoldState>,
    coupling: Coupling,
    modulated_air: f64,
    eddy_length_m: f64,
    motion: SourceMotion,
    register: Register,
    groove: Vec<f32>,
    shapes: Vec<&'a Envelope>,
    glide: Option<&'a Envelope>,
    transitions: Vec<Option<&'a Diphone>>,
}
/// Optional actor direction. Indices refer to the solved plan, including rests.
/// With no focus, neighbouring accents share prominence. With focus, the
/// following words in the same breath move to a lower pitch register.
#[derive(Clone, Copy, Debug, Default)]
pub struct Phrasing {
    /// Index of the vowel to emphasize. A consonant or rest is invalid.
    pub focus: Option<usize>,
    /// Fraction of the emphasis and post-focus compression, in 0..=1.
    pub strength: f64,
}

fn contour(
    plan: &Plan<'_>,
    phonation: Phonation,
    inertial: bool,
    phrasing: Option<Phrasing>,
) -> Vec<f32> {
    let focus = phrasing.and_then(|p| p.focus.map(|i| (plan.spans[i], p.strength)));
    // Weight the local stress train by recovery time. Do this per span,
    // before sampling the contour. No rhythmic oscillator or pitch jitter.
    let mut weights = vec![];
    if let Some(style) = phrasing {
        let mut previous = None;
        let mut after_focus = false;
        for (i, s) in plan.spans.iter().enumerate() {
            if s.phone == "sil" && s.len() >= RATE / 20 {
                previous = None;
                after_focus = false;
            }
            let mut weight = 1.;
            if s.stress || style.focus == Some(i) {
                let t = s.first + s.len() / 2;
                let recovery =
                    previous.map_or(1., |last: u32| ease((t - last) as f64 / (SR * 0.49)));
                weight = 0.46 + 0.48 * recovery;
                if let Some((f, amount)) = focus {
                    if s.first == f.first {
                        weight = 1. + 0.5 * amount;
                        after_focus = true;
                    } else if after_focus {
                        weight *= 1. - 0.68 * amount;
                    }
                }
                previous = Some(t);
            }
            weights.push(weight);
        }
    }
    let mut pitch = vec![plan.identity.pitch_hz; plan.samples() as usize];
    let mut start = 0;
    let mut end = 0;
    let mut last_nucleus = 0;
    // A very short break can close the airway without starting a new
    // intonation group. Leave the PCM silence and timing untouched.
    let in_group = |s: &&crate::Span<'_>| s.phone != "sil" || (inertial && s.len() < RATE / 20);
    for (j, p) in plan.spans.iter().enumerate() {
        if p.phone == "sil" {
            continue;
        }
        if p.first >= end {
            start = p.first;
            end = plan.spans[j..]
                .iter()
                .take_while(in_group)
                .last()
                .unwrap()
                .end;
            last_nucleus = plan.spans[j..]
                .iter()
                .take_while(|s| s.end <= end)
                .filter(|s| feedback::nucleus(s.phone))
                .last()
                .map_or(end, |s| s.end);
        }
        let mid = p.first + p.len() / 2;
        let a = plan.intent;
        let terminal = plan.samples() - end < RATE / 3;
        for n in p.first..p.end {
            let sec = n as f64 / SR;
            let pos = (n - start) as f64 / (end - start) as f64;
            let left = (end - n) as f64 / SR;
            if phonation.pulse() {
                let elapsed = (n - start) as f64 / SR;
                let head = ease(elapsed / 0.18);
                let voiced_left = last_nucleus.saturating_sub(n) as f64 / SR;
                let tail = ease(1. - voiced_left / if inertial { 0.215 } else { 0.185 });
                let landing = if terminal {
                    if a.question { 1.49 } else { 0.73 }
                } else {
                    0.95
                };
                let mut factor = 1.12 + 0.065 * head - 0.255 * pos;
                // Accents lift whole vowel groups, with stronger movement
                // in the first part of the breath. No global syllable LFO.
                for (i, s) in plan
                    .spans
                    .iter()
                    .enumerate()
                    .take(j + 7)
                    .skip(j.saturating_sub(6))
                {
                    let selected = focus.is_some_and(|(f, _)| f.first == s.first);
                    if (s.stress || selected) && s.first >= start && s.end <= end {
                        let dt = (n as f64 - s.first as f64 - 0.68 * s.len() as f64) / SR;
                        let lift = (0.27 - 0.05 * pos) * (-(dt / 0.088).powi(2)).exp()
                            - 0.132 * (-((dt + 0.156) / 0.085).powi(2)).exp();
                        factor += weights.get(i).copied().unwrap_or(1.) * lift;
                    }
                }
                if let Some((f, amount)) = focus
                    && f.first >= start
                    && f.end <= end
                {
                    factor -= 0.095 * amount * ease((n as f64 - f.end as f64) / (SR * 0.20));
                }
                factor = mix(factor, landing, tail);
                // Expand deviations in log frequency, not absolute hertz.
                // Saturate large excursions before the common tension lag.
                if phonation.accented() {
                    let excursion = (factor.max(0.5) / 1.075).ln();
                    factor = 1.075 * (0.445 * (3.9 * excursion).tanh()).exp();
                }
                if !inertial {
                    factor += 0.013 * (sec * 38.).sin() + 0.005 * (sec * 117.).sin();
                }
                pitch[n as usize] = plan.identity.pitch_hz
                    * (factor as f32 + 0.13 * a.arousal + 0.04 * a.projection).clamp(0.61, 1.65);
                continue;
            }
            let mut factor =
                1.09 - 0.18 * pos + 0.07 * (sec * 11.).sin() - 0.034 * (sec * 22.).cos();
            let rise = if a.question && plan.samples() - end < RATE / 4 {
                0.42
            } else {
                -0.21
            };
            factor += rise * ease(1. - left / 0.195);
            factor +=
                0.012 * (sec * 38.).sin() + 0.004 * (sec * 117.).sin() + 0.003 * (sec * 431.).sin();
            for s in &plan.spans[j.saturating_sub(3)..(j + 4).min(plan.spans.len())] {
                if s.stress && s.first >= start && s.end < end {
                    let dt = (n as f64 - s.first as f64 - 0.63 * s.len() as f64) / SR;
                    factor += 0.195 * (-(dt / 0.096).powi(2)).exp()
                        - 0.09 * (-((dt + 0.135) / 0.08).powi(2)).exp();
                }
            }
            factor += 0.02 * ((n as f64 - mid as f64) * TAU / p.len() as f64).cos();
            factor = 1. + 1.43 * (factor - 1.);
            pitch[n as usize] = plan.identity.pitch_hz
                * (factor as f32 + 0.13 * a.arousal + 0.04 * a.projection).clamp(0.61, 1.65);
        }
    }
    pitch
}

#[derive(Clone, Copy)]
struct Gesture<'a> {
    shape: &'a Envelope,
    phone: &'a str,
    voiced: f64,
    gain: f64,
    burst: f64,
    glide: Option<(&'a Envelope, f64)>,
    phase: f64,
}
impl<'a> Drive<'a> {
    /// Sample the caller's geometry once. All trials see the same lung/rig trajectory.
    pub fn capture(
        plan: &'a Plan<'a>,
        geometry: impl FnMut(u32) -> Geometry,
        lookup: impl Fn(&str) -> Option<&'a Envelope>,
    ) -> Result<Self, Error> {
        Self::capture_with(Phonation::Original, plan, geometry, lookup)
    }

    pub fn capture_with(
        phonation: Phonation,
        plan: &'a Plan<'a>,
        geometry: impl FnMut(u32) -> Geometry,
        lookup: impl Fn(&str) -> Option<&'a Envelope>,
    ) -> Result<Self, Error> {
        Self::capture_model(phonation, None, None, None, plan, geometry, lookup)
    }

    /// Continuous muscle activation in place of fixed vibrato and
    /// constant-slope ramps. No phase reset on consonants or rests.
    /// Sensitivity is fractional pitch change per kPa relative to the
    /// working pressure. Zero isolates the muscle model. This reduced
    /// coupling does not model acoustic waves returning from the lips.
    pub fn capture_inertial(
        sensitivity: f64,
        plan: &'a Plan<'a>,
        geometry: impl FnMut(u32) -> Geometry,
        lookup: impl Fn(&str) -> Option<&'a Envelope>,
    ) -> Result<Self, Error> {
        Self::capture_model(
            Phonation::BoundedFlow,
            Some(sensitivity),
            None,
            None,
            plan,
            geometry,
            lookup,
        )
    }

    /// Apply phrasing upstream of the pressure coupling and laryngeal
    /// muscle. This does not splice PCM or move the articulation clock.
    pub fn capture_phrased(
        sensitivity: f64,
        style: Phrasing,
        plan: &'a Plan<'a>,
        geometry: impl FnMut(u32) -> Geometry,
        lookup: impl Fn(&str) -> Option<&'a Envelope>,
    ) -> Result<Self, Error> {
        Self::capture_model(
            Phonation::BoundedFlow,
            Some(sensitivity),
            Some(style),
            None,
            plan,
            geometry,
            lookup,
        )
    }

    /// Capture one finite-reserve trajectory for all physical trials.
    /// No fold length or respiratory parameters are inferred from the rig.
    pub fn capture_body(
        sensitivity: f64,
        body: Body,
        style: Option<Phrasing>,
        plan: &'a Plan<'a>,
        geometry: impl FnMut(u32) -> Geometry,
        lookup: impl Fn(&str) -> Option<&'a Envelope>,
    ) -> Result<Self, Error> {
        Self::capture_model(
            Phonation::BoundedFlow,
            Some(sensitivity),
            style,
            Some((body, Register::default(), None)),
            plan,
            geometry,
            lookup,
        )
    }

    /// Couple finite breath to the internal airway and fold margins.
    /// The listener and recognition system are outside this closed loop.
    pub fn capture_coupled(
        sensitivity: f64,
        body: Body,
        coupling: Coupling,
        style: Option<Phrasing>,
        plan: &'a Plan<'a>,
        geometry: impl FnMut(u32) -> Geometry,
        lookup: impl Fn(&str) -> Option<&'a Envelope>,
    ) -> Result<Self, Error> {
        Self::capture_moving(
            sensitivity,
            body,
            coupling.into(),
            style,
            plan,
            geometry,
            lookup,
        )
    }

    /// Capture the evolution of fold area and the anterior turbulent
    /// cavity. Geometry and flow are sampled on the original plan clock.
    pub fn capture_moving(
        sensitivity: f64,
        body: Body,
        motion: SourceMotion,
        style: Option<Phrasing>,
        plan: &'a Plan<'a>,
        geometry: impl FnMut(u32) -> Geometry,
        lookup: impl Fn(&str) -> Option<&'a Envelope>,
    ) -> Result<Self, Error> {
        Self::capture_register(
            sensitivity,
            body,
            Register {
                motion,
                ..Register::default()
            },
            style,
            plan,
            geometry,
            lookup,
        )
    }

    /// Drive connected utterances from the same clock as the body and rig.
    pub fn capture_register(
        sensitivity: f64,
        body: Body,
        register: Register,
        style: Option<Phrasing>,
        plan: &'a Plan<'a>,
        geometry: impl FnMut(u32) -> Geometry,
        lookup: impl Fn(&str) -> Option<&'a Envelope>,
    ) -> Result<Self, Error> {
        Self::capture_model(
            Phonation::BoundedFlow,
            Some(sensitivity),
            style,
            Some((body, register.validate()?, None)),
            plan,
            geometry,
            lookup,
        )
    }

    /// Use a self-excited transverse mode in place of the commanded
    /// glottal cycle. Set the alternate contact and lag models to zero.
    /// F0 is measured between crossings, including while tension changes.
    pub fn capture_self_excited(
        sensitivity: f64,
        anatomy: (Body, Tissue),
        register: Register,
        style: Option<Phrasing>,
        plan: &'a Plan<'a>,
        geometry: impl FnMut(u32) -> Geometry,
        lookup: impl Fn(&str) -> Option<&'a Envelope>,
    ) -> Result<Self, Error> {
        Self::capture_adaptive(
            sensitivity,
            (anatomy.0, anatomy.1, Adaptation::default()),
            register,
            style,
            plan,
            geometry,
            lookup,
        )
    }

    /// Drive reversible changes in stiffness and vertical phase lag from
    /// mechanical load and recent abduction. Zero preserves the original
    /// self-excited source.
    pub fn capture_adaptive(
        sensitivity: f64,
        anatomy: (Body, Tissue, Adaptation),
        register: Register,
        style: Option<Phrasing>,
        plan: &'a Plan<'a>,
        geometry: impl FnMut(u32) -> Geometry,
        lookup: impl Fn(&str) -> Option<&'a Envelope>,
    ) -> Result<Self, Error> {
        Self::capture_interacting(
            sensitivity,
            (anatomy.0, anatomy.1, anatomy.2, Interaction::default()),
            register,
            style,
            plan,
            geometry,
            lookup,
        )
    }

    /// Resolve oral, tracheal and glottal pressures simultaneously for
    /// flow, then feed the pressure drop back to the next tissue step.
    pub fn capture_interacting(
        sensitivity: f64,
        anatomy: (Body, Tissue, Adaptation, Interaction),
        register: Register,
        style: Option<Phrasing>,
        plan: &'a Plan<'a>,
        geometry: impl FnMut(u32) -> Geometry,
        lookup: impl Fn(&str) -> Option<&'a Envelope>,
    ) -> Result<Self, Error> {
        if !(0. ..=1.).contains(&anatomy.3.oral)
            || !(0. ..=1.).contains(&anatomy.3.stop_carry)
            || !(0. ..=1.).contains(&anatomy.3.lead)
            || (anatomy.3.oral > 0. && register.motion.coupling.airway_m.is_none())
            || !(0. ..=1.).contains(&anatomy.2.carry)
            || !(0. ..=1.).contains(&anatomy.2.load)
            || !(0. ..=1.).contains(&anatomy.2.recruitment)
            || register.compliance != 0.
            || register.motion.coupling.margin_lag_s != 0.
        {
            return Err(Error::Control);
        }
        Self::capture_model(
            Phonation::BoundedFlow,
            Some(sensitivity),
            style,
            Some((
                anatomy.0,
                register.validate()?,
                Some((anatomy.1.validate()?, anatomy.2, anatomy.3)),
            )),
            plan,
            geometry,
            lookup,
        )
    }

    /// Edge trajectory at audio rate, only for self-excited captures.
    pub fn vibration(&self, n: usize) -> Option<FoldState> {
        self.vibration.get(n).copied()
    }

    /// Drive the aspiration part of sonorants with the moving glottal
    /// opening. The turbulent source of a fricative is downstream.
    pub fn with_glottal_aspiration(mut self, amount: f64) -> Result<Self, Error> {
        if self.body.is_empty() || !(0. ..=1.).contains(&amount) {
            return Err(Error::Control);
        }
        self.modulated_air = amount;
        Ok(self)
    }

    /// Effective correlation length of glottal turbulence in metres.
    /// This limits the bandwidth of the stochastic source on voiced
    /// sonorants. It does not redistribute the loss to periodic partials.
    /// Zero disables this experimental loss model.
    pub fn with_aspiration_length(mut self, metres: f64) -> Result<Self, Error> {
        if self.body.is_empty() || !(0. ..=0.004).contains(&metres) {
            return Err(Error::Control);
        }
        self.eddy_length_m = metres;
        Ok(self)
    }

    /// End of sample on a body-driven capture. Independent of listener pose.
    pub fn physiology(&self, n: usize) -> Option<Physiology> {
        self.body.get(n).copied()
    }

    fn capture_model(
        phonation: Phonation,
        sensitivity: Option<f64>,
        phrasing: Option<Phrasing>,
        anatomy: Option<Anatomy>,
        plan: &'a Plan<'a>,
        mut geometry: impl FnMut(u32) -> Geometry,
        lookup: impl Fn(&str) -> Option<&'a Envelope>,
    ) -> Result<Self, Error> {
        if plan.dry.is_some()
            || sensitivity.is_some_and(|x| !(0. ..=0.20).contains(&x))
            || phrasing.is_some_and(|style| {
                !(0. ..=1.).contains(&style.strength)
                    || style.focus.is_some_and(|i| {
                        !plan
                            .spans
                            .get(i)
                            .is_some_and(|s| feedback::nucleus(s.phone))
                    })
            })
        {
            return Err(Error::Control);
        }
        let shape = |p: &str| {
            let e = lookup(p).ok_or(Error::Unsupported)?;
            if !(-90.0..=0.).contains(&e.level)
                || e.db.iter().any(|d| !(-150.0..=0.).contains(d))
                || e.onset
                    .iter()
                    .chain(&e.offset)
                    .any(|d| !(-70.0..=70.).contains(d))
            {
                return Err(Error::Control);
            }
            Ok(e)
        };
        let mut shapes = Vec::new();
        let mut glide = None;
        let resting = plan
            .spans
            .iter()
            .find(|p| p.phone != "sil")
            .ok_or(Error::Partition)?
            .phone;
        for s in &plan.spans {
            if s.phone == "wa" {
                glide = Some(shape("w")?)
            }
            shapes.push(shape(match s.phone {
                "sil" if resting == "wa" => "a",
                "sil" => resting,
                "wa" => "a",
                p => p,
            })?);
        }
        let mut source = plan.branch(Branch::Constriction)?;
        let ratio = anatomy
            .map(|(body, _, _)| body.frequency_ratio())
            .transpose()?
            .unwrap_or(1.);
        let register = anatomy.map(|(_, r, _)| r).unwrap_or_default();
        let motion = register.motion;
        let mut vibration = Vec::new();
        let interaction = anatomy
            .and_then(|(_, _, t)| t.map(|x| x.2))
            .unwrap_or_default();
        source.stop_carry = interaction.stop_carry as f32;
        if let Some((_, _, Some((_, a, _)))) = anatomy {
            source.carry = a.carry as f32;
        }
        source.breathing = anatomy.map(|(b, _, tissue)| {
            let mut breathing = Breathing::new(
                (b, motion.coupling),
                motion.fold,
                motion.relaxation_s.unwrap_or(0.004),
            );
            if interaction.oral > 0. {
                breathing.oral = Some((Default::default(), interaction.oral));
            }
            breathing.folds = tissue.map(|(t, response, _)| {
                Folds::new(t)
                    .with_response(response.load)
                    .with_recruitment(response.recruitment)
            });
            breathing
        });
        let mut groove = Vec::new();
        let mut groove_state = motion::Groove::default();
        let mut phone_index = 0;
        let mut body = Vec::with_capacity(if anatomy.is_some() {
            plan.samples() as usize
        } else {
            0
        });
        let mut frames = Vec::with_capacity(plan.samples() as usize);
        let mut closures = Vec::new();
        let mut tension = plan.identity.pitch_hz as f64;
        // A 12 ms time constant for laryngeal tension, including between
        // spans. Do not restart the excitation at an acoustic boundary.
        let rate = 1. - (-1. / (0.012 * SR)).exp();
        let mut muscle = continuity::Tension::new(tension * ratio);
        let mut contact = register::Contact::default();
        let mut command = contour(plan, phonation, sensitivity.is_some(), phrasing);
        register::direct(plan, phrasing, &mut command, register.inflection);
        if !plan.intent.whisper {
            register::lead(&mut command, interaction.lead);
        }
        for (n, mut pitch) in command.into_iter().enumerate() {
            if let Some(slope) = sensitivity {
                let pressure = source.transglottal_pa();
                let target = continuity::loaded_pitch(f64::from(pitch), slope, pressure);
                pitch = muscle.advance(target * ratio) as f32;
            } else if phonation != Phonation::Original {
                let target = tension + rate * (pitch as f64 - tension);
                tension = if phonation == Phonation::BoundedFlow {
                    // Bound |d(period)/dt|, so rapid landings cannot
                    // change the period by more than ~1.2% per cycle.
                    let period = SR / tension;
                    SR / (SR / target).clamp(period - 0.012, period + 0.012)
                } else {
                    target
                };
                pitch = tension as f32;
            }
            let g = geometry(n as u32);
            let phase = source.phase();
            let fall = (register.compliance > 0. && !plan.intent.whisper).then(|| {
                (
                    contact.step(source.transglottal_pa(), f64::from(pitch), phase),
                    register.compliance as f32,
                )
            });
            let sample = source.advance(g, Some(pitch), fall)?;
            if motion.jet > 0. {
                if n >= plan.spans[phone_index].end as usize {
                    phone_index += 1;
                }
                groove.push(groove_state.advance(
                    plan.spans[phone_index].phone,
                    g,
                    sample.pressure_pa,
                ));
            }
            if let Some(b) = &source.breathing {
                body.push(b.state);
            }
            if let Some(folds) = source.breathing.as_ref().and_then(|b| b.folds.as_ref()) {
                let state = folds.state;
                if let (Some(period), Some(fraction)) = (state.period, state.crossing) {
                    closures.push((n, period, fraction));
                }
                vibration.push(state);
            } else if phase < 0.475
                && source.phase() >= 0.475
                && (anatomy.is_none() || sample.f0_hz > 0.)
            {
                let period = if anatomy.is_some() {
                    SR / f64::from(sample.f0_hz)
                } else {
                    SR / f64::from(pitch)
                };
                closures.push((n, period, ((0.475 - phase) as f64 * period).min(1.)));
            }
            frames.push((g, sample));
        }
        Ok(Self {
            phonation,
            fractional: sensitivity.is_some(),
            connected: false,
            glide_tracking: 0.,
            release_resonance: 0.,
            flow_anchor: interaction.flow_anchor,
            tract_phase: false,
            aspiration: false,
            tract_release: false,
            cavities: None,
            flow_spectrum: 0.,
            outlets: Vec::new(),

            transitions: Vec::new(),
            plan,
            frames,
            body,
            vibration,
            shapes,
            glide,
            closures,
            coupling: motion.coupling,
            motion,
            register,
            groove,
            modulated_air: 0.,
            eddy_length_m: 0.,
        })
    }
    /// Evaluate excitation strength and phase at the same fractional
    /// closure instant. Enabled by default for inertial capture.
    pub fn with_fractional_closures(mut self) -> Self {
        self.fractional = true;
        self
    }

    /// Infer phase from the acoustic transfer before partitioning its
    /// power between periodic excitation and breath. A zero in the
    /// periodic fraction must not rotate unrelated lower harmonics.
    pub fn with_tract_phase(mut self) -> Self {
        self.tract_phase = true;
        self
    }

    /// Give turbulent flow its own low-frequency radiation efficiency.
    /// No aspiration correction on a jet, whisper or periodic component.
    pub fn with_radiated_aspiration(mut self) -> Self {
        self.aspiration = true;
        self
    }

    /// Link the envelopes of neighbouring voiced sounds.
    pub fn with_connected_voicing(mut self) -> Self {
        self.connected = true;
        self
    }

    /// Drive voiceless plosives from the tract opening and measured flow
    /// in this trace rather than a separate acoustic release timer.
    pub fn with_tract_release(mut self) -> Self {
        self.tract_release = true;
        self
    }

    /// Blend the reduced transmission-line response into the pressure
    /// spectrum. A closed velopharyngeal port is an explicit ablation.
    /// Strength zero preserves the historical renderer exactly.
    pub fn with_cavities(mut self, strength: f64, model: Cavities) -> Result<Self, Error> {
        if !(0. ..=1.).contains(&strength) {
            return Err(Error::Control);
        }
        self.cavities = (strength > 0.).then_some((strength, model));
        Ok(self)
    }

    /// Use the low-frequency slope of the simulated glottal flow as
    /// well as the closure phase. No excitation is added to whispers.
    pub fn with_flow_spectrum(mut self, strength: f64) -> Result<Self, Error> {
        if !(0. ..=1.).contains(&strength) {
            return Err(Error::Control);
        }
        self.flow_spectrum = strength;
        Ok(self)
    }

    pub fn state(&self, n: usize) -> Option<Sample> {
        self.frames.get(n).map(|p| p.1)
    }

    pub fn with_diphones(
        mut self,
        lookup: impl Fn(&str, &str) -> Option<&'a Diphone>,
    ) -> Result<Self, Error> {
        self.transitions.clear();
        for w in self.plan.spans.windows(2) {
            let e = if w.iter().any(|s| matches!(s.phone, "sil" | "wa")) {
                None
            } else {
                lookup(w[0].phone, w[1].phone)
            };
            if let Some(p) = e
                && (!(0.0..=1.).contains(&p.weight)
                    || p.knots.iter().any(|k| {
                        !(-110.0..=0.).contains(&k.level)
                            || !(0.0..=1.).contains(&k.periodicity)
                            || k.db.iter().any(|v| !(-150.0..=0.).contains(v))
                    }))
            {
                return Err(Error::Control);
            }
            self.transitions.push(e);
        }
        Ok(self)
    }
    fn anchor(&self, i: usize) -> f64 {
        let s = self.plan.spans[i];
        if stop(s.phone) && !voiced(s.phone) {
            s.end as f64 - (0.011 * SR).min(s.len() as f64 * 0.4)
        } else {
            (s.first + s.end) as f64 * 0.5
        }
    }
    fn transition(&self, n: usize, i: usize) -> Option<(Section, f64)> {
        let j = if (n as f64) < self.anchor(i) {
            i.checked_sub(1)?
        } else {
            i
        };
        let d = self.transitions.get(j)?.as_ref()?;
        let t = ((n as f64 - self.anchor(j)) / (self.anchor(j + 1) - self.anchor(j))).clamp(0., 1.);
        let k = ((t * 4.) as usize).min(3);
        let (a, b) = (&d.knots[k], &d.knots[k + 1]);
        let f = t * 4. - k as f64;
        let db = std::array::from_fn(|i| mix(a.db[i], b.db[i], f));
        let section = Section {
            db,
            level: mix(a.level, b.level, f),
            periodicity: mix(a.periodicity, b.periodicity, f),
        };
        // A common centre prevents a step between two different contexts.
        let edge = if self.phonation.pulse() { 3.8 } else { 8. };
        Some((section, d.weight * ease(t * edge) * ease((1. - t) * edge)))
    }

    /// Follow the sampled jaw, rounding and tongue release between
    /// constriction and nucleus. Enables the corresponding PCM comparison
    /// in select_with_register. Zero retains the original interpolation.
    pub fn with_glide_tracking(mut self, amount: f64) -> Result<Self, Error> {
        if !(0. ..=1.).contains(&amount)
            || (amount > 0. && !self.connected)
            || (amount == 0. && self.release_resonance > 0.)
        {
            return Err(Error::Control);
        }
        self.glide_tracking = amount;
        Ok(self)
    }

    /// Follow the two low resonances of a moving posterior constriction.
    /// Requires connected voicing and an existing trajectory. The new
    /// spectral and selection terms are both off at zero.
    pub fn with_release_resonance(mut self, amount: f64) -> Result<Self, Error> {
        if !(0. ..=1.).contains(&amount) || (amount > 0. && self.glide_tracking == 0.) {
            return Err(Error::Control);
        }
        self.release_resonance = amount;
        Ok(self)
    }

    fn release_modes(&self, n: usize, i: usize, k: Profile) -> Option<resonance::Release> {
        if self.release_resonance == 0. {
            return None;
        }
        let spans = &self.plan.spans;
        let s = spans[i];
        let (start, end) = match s.phone {
            "wa" => (s.first, s.end),
            "w" if spans.get(i + 1).is_some_and(|s| s.phone == "a") => (s.first, spans[i + 1].end),
            "a" if i > 0 && spans[i - 1].phone == "w" => (spans[i - 1].first, s.end),
            _ => return None,
        };
        let len = f64::from(end - start);
        let x = (n as f64 - f64::from(start)) / len;
        let progress = self.release_progress(start, end, n as f64, k, ease((x - 0.1) / 0.55));
        let fade = (0.12 * len).min(SR * 0.015);
        let edge = ease(x * len / fade) * ease((1. - x) * len / fade);
        Some(resonance::Release::new(
            self.frames[n].0,
            progress,
            edge * self.release_resonance,
        ))
    }

    fn release_progress(&self, start: u32, end: u32, n: f64, k: Profile, nominal: f64) -> f64 {
        if self.glide_tracking == 0. {
            return nominal;
        }
        let len = f64::from(end - start);
        let x = (n - f64::from(start)) / len;
        if x <= 0.18 {
            return mix(nominal, 0., self.glide_tracking);
        }
        if x >= 0.76 {
            return mix(nominal, 1., self.glide_tracking);
        }
        let shape = |at: f64| {
            let g = self.frames[start as usize + (len * at) as usize].0;
            [g.rounding, g.back, g.jaw, g.width_m * 30.].map(f64::from)
        };
        let from = shape(0.18);
        let to = shape(0.76);
        let current = shape(x);
        let mut length = 0.;
        let mut advance = 0.;
        for j in 0..4 {
            let d = to[j] - from[j];
            length += d * d;
            advance += (current[j] - from[j]) * d;
        }
        // Regularize a stationary rig towards the time trajectory.
        let u = (advance + 0.05 * (x - 0.18) / 0.58) / (length + 0.05);
        let width = (0.50 * k.glide).clamp(0.40, 1.);
        let progress = ease(0.5 + (u - 0.5) / width);
        mix(nominal, progress, self.glide_tracking)
    }

    fn gesture(&self, i: usize, n: f64, k: Profile) -> Gesture<'a> {
        let s = self.plan.spans[i];
        let p = s.phone;
        let e = self.shapes[i];
        let remaining = (s.end as f64 - n) / SR;
        let is_stop = stop(p);
        let release: f64 = if voiced(p) {
            0.012
        } else if p == "k" {
            0.022
        } else {
            0.016
        };
        let t = 1. - remaining / release.min(0.55 * s.len() as f64 / SR);
        let burst = if !self.outlets.is_empty() && outlet::active(p) {
            0.
        } else if self.tract_release && is_stop && !voiced(p) {
            let (_, _, jet) = crate::tract::release(s, n as u32);
            let flow = self.frames[n as usize].1.flow_m3_s as f64;
            f64::from(jet) * 0.8 * (flow / 0.00014).clamp(0., 1.).sqrt()
        } else if is_stop {
            ease(t / 0.125) * (1. - ease((t - 0.18) / 0.82))
        } else {
            0.
        };
        let mut level = e.level;
        if is_stop {
            level = if voiced(p) { -24. } else { -65. };
            if self.phonation.pulse() && voiced(p) {
                level -= if self.phonation.accented() { 8. } else { 4. };
            }
        }
        let pos = ((n - s.first as f64) / s.len() as f64).clamp(0., 1.);
        if !is_stop {
            // Do not re-attack the level at every voiced gesture inside
            // a single air stream. Keep onset/release at true boundaries.
            let linked = self.connected && sonorant(p);
            let adjacent = if pos < 0.44 {
                i.checked_sub(1)
            } else {
                Some(i + 1)
            };
            let carry = linked
                && adjacent
                    .and_then(|j| self.plan.spans.get(j))
                    .is_some_and(|s| sonorant(s.phone));
            let attack = if carry { 6. } else { 21. };
            let effort = if linked && !self.plan.intent.whisper {
                self.register.support
            } else {
                0.
            };
            level += 1.7 - (pos - 0.44).powi(2) * mix(attack, 3., effort);
        }
        if s.stress {
            level += 1.1
        }
        let mut gain = amp(level);
        if is_stop {
            gain += burst
                * amp(if self.phonation.accented() {
                    -20.
                } else if self.phonation.pulse() {
                    -23.
                } else if voiced(p) {
                    -28.
                } else {
                    -25.
                })
        }
        if p == "sil" {
            gain = 0.
        }
        let glide = if self.connected && p == "wa" {
            let w = self.glide.unwrap();
            let u = self.release_progress(s.first, s.end, n, k, ease((pos - 0.1) / 0.55));
            gain *= amp(self.glide_tracking * (1. - u) * (w.level - e.level));
            Some((w, u))
        } else {
            None
        };
        Gesture {
            shape: e,
            phone: p,
            voiced: if voiced(p) { 1. - 0.38 * burst } else { 0. },
            gain,
            burst,
            glide,
            phase: if is_stop { 0. } else { (pos - 0.5) * 1.8 },
        }
    }

    fn pair(&self, i: usize, n: f64, k: Profile) -> (Gesture<'a>, Gesture<'a>, f64) {
        let s = self.plan.spans[i];
        let local = self.gesture(i, n, k);
        for j in [i.checked_sub(1), Some(i)].into_iter().flatten() {
            let Some(&w) = self.plan.widths.get(j) else {
                continue;
            };
            let a = self.plan.spans[j];
            let b = self.plan.spans[j + 1];
            let d = n - a.end as f64;
            let r = (w as f64 * k.glide).min(0.49 * a.len().min(b.len()) as f64);
            let d = if stop(b.phone) {
                d + r * 0.68
            } else if stop(a.phone) {
                d + r * 0.32
            } else {
                d
            };
            if self.glide_tracking > 0. && a.phone == "w" && b.phone == "a" && d.abs() < r {
                // Both the nominal and physical paths must reach the
                // neighbouring single gestures at the blend edges.
                let nominal = ease(0.5 + 0.5 * d / r);
                let u = self.release_progress(a.first, b.end, n, k, nominal);
                return (
                    self.gesture(j, n, k),
                    self.gesture(j + 1, n, k),
                    mix(nominal, u, 4. * nominal * (1. - nominal)),
                );
            }
            if d.abs() < r {
                return (
                    self.gesture(j, n, k),
                    self.gesture(j + 1, n, k),
                    ease(0.5 + 0.5 * d / r),
                );
            }
        }
        if s.phone == "wa" && !self.connected {
            let w = Gesture {
                shape: self.glide.unwrap(),
                phone: "w",
                ..local
            };
            return (
                w,
                local,
                ease(((n - s.first as f64) / s.len() as f64 - 0.1) / 0.55),
            );
        }
        (local, local, 0.)
    }

    // Measure the opening and return from the actual simulated flow.
    // The envelopes already include a spectral slope. Retain the phase
    // of the derivative with a regularized closure as high-band fallback.
    fn pulse(&self, n: usize, duration: f64, lag: f64) -> [f64; N / 2 + 1] {
        let mut re = [0.; N];
        let mut im = [0.; N];
        let mut scale = 0f64;
        let first = n.saturating_sub((duration * 0.475).ceil() as usize).max(1);
        let after = if self.flow_anchor { 0.32 } else { 0.12 };
        let end = (n + (duration * after).ceil() as usize).min(self.frames.len());
        let mut peak = (0., n);
        for j in first..end {
            let d = (self.frames[j - 1].1.flow_m3_s - self.frames[j].1.flow_m3_s) as f64;
            let d = if self.flow_anchor {
                let t = (j as f64 - n as f64) / duration;
                let weighted = d * ease((t + 0.475) / 0.10) * ease((0.32 - t) / 0.08);
                if (-0.10..=0.25).contains(&t) && weighted > peak.0 {
                    peak = (weighted, j);
                }
                weighted
            } else {
                d
            };
            re[(N + j - n) % N] = d;
            scale += d.max(0.);
        }
        // Subsample peak of -dQ/dt. Index j denotes the backward
        // difference, which will be advanced by half a sample once.
        let anchor_delay = if self.flow_anchor && peak.0 > 0. {
            let at = (N + peak.1 - n) % N;
            let l = re[(at + N - 1) % N];
            let r = re[(at + 1) % N];
            let vertex = if l < peak.0 && r < peak.0 {
                0.5 * (r - l) / (2. * peak.0 - l - r)
            } else {
                0.
            };
            peak.1 as f64 - n as f64 + vertex
        } else if self.fractional {
            lag - 0.5
        } else {
            lag
        };
        forward_fft(&mut re, &mut im).unwrap();
        std::array::from_fn(|k| {
            let w = TAU * k as f64 / N as f64;
            // The backward difference stored at j estimates the derivative
            // at j - 1/2. Its array origin is thus half a sample late.
            let delay = anchor_delay;
            let (s, c) = (w * delay).sin_cos();
            let anchor = if self.coupling.margin_lag_s > 0. {
                // In the stop band of the margin, the flow derivative is
                // too weak to provide a stable phase. Anchor it to closure.
                scale * (0.17 + 0.43 * ease((w * SR * self.coupling.margin_lag_s - 0.8) / 2.5))
                    + 1e-6
            } else {
                0.17 * scale + 1e-6
            };
            (im[k] - anchor * s).atan2(re[k] + anchor * c)
        })
    }

    fn response(
        &self,
        n: usize,
        i: usize,
        k: Profile,
        period: Option<(f64, f64)>,
        rng: &mut u32,
        pcm: &mut [f64],
    ) {
        let (g, y) = self.frames[n];
        let plan = self.plan;
        let (a, b, t) = self.pair(i, n as f64, k);
        let transition = self.transition(n, i);
        let shape = transition.as_ref().map(|(s, w)| (&s.db, *w));
        let voice = if plan.intent.whisper {
            0.
        } else {
            mix(a.voiced, b.voiced, t)
        };
        if period.is_some() && voice == 0. {
            return;
        }
        let jet = |x: Gesture| {
            if fricative(x.phone) {
                1.
            } else if x.phone == "ʁ" {
                0.58
            } else {
                x.burst
            }
        };
        let hiss = mix(jet(a), jet(b), t);
        let separated = self.phonation != Phonation::Original;
        let flow_pulse = self.phonation.pulse();
        let accented = self.phonation.accented();
        let weight = |test: fn(&str) -> bool| {
            mix(
                u8::from(test(a.phone)) as f64,
                u8::from(test(b.phone)) as f64,
                t,
            )
        };
        let moving_modes = self.release_modes(n, i, k);
        let sibilance = weight(|p| matches!(p, "s" | "z"));
        let moving_jet = if self.motion.jet > 0. && period.is_none() {
            let post = weight(|p| matches!(p, "ʃ" | "ʒ"));
            (sibilance + post > 0.).then(|| {
                motion::Jet::new(
                    g,
                    f64::from(self.groove[n]),
                    sibilance,
                    post,
                    self.motion.jet,
                )
            })
        } else {
            None
        };
        let closure = weight(stop);
        let release = mix(a.burst, b.burst, t);
        let sonority = if plan.intent.whisper {
            0.
        } else {
            voice * (1. - hiss) * (1. - closure)
        };
        let mut gain = mix(a.gain, b.gain, t);
        if let Some((section, w)) = &transition
            && (separated || !stop(self.plan.spans[i].phone))
        {
            let coupling = if separated { 1. - closure } else { 1. };
            gain = mix(gain, amp(section.level), w * 0.82 * coupling);
        }
        let passage = (y.aperture_m2 as f64 / 0.00015).clamp(0., 1.);
        let air = (y.pressure_pa as f64 / 690.).sqrt();
        let drive = if let Some((_, lag)) = period {
            let flow = if self.fractional {
                continuity::closure_flow(self.frames[n.saturating_sub(1)].1, y, lag)
            } else {
                f64::from(y.flow_m3_s)
            };
            let flow_envelope = (flow / 0.00028).clamp(0., 1.45);
            mix(air, flow_envelope, 0.27)
        } else {
            air
        };
        if let Some(jet) = &moving_jet {
            gain *= jet.gain;
        }
        if let Some((duration, _)) = period
            && self.motion.fold > 0.
            && sonority > 0.
        {
            // Use the area reached during this cycle as well as the
            // instantaneous flow at closure. Bound short onset cycles.
            let start = n.saturating_sub((duration * 0.49).ceil() as usize);
            let area = self.body[start..=n]
                .iter()
                .map(|b| b.glottal_m2)
                .fold(0., f64::max);
            let relative_area = (area / 0.000012).clamp(0.60, 1.3);
            gain *= mix(1., relative_area, self.motion.fold * sonority);
        }
        let outlet = passage.max(y.velum as f64).max(hiss);
        let mut dynamics = 0.92 + 0.15 * (n as f64 / SR * 13.).sin();
        if separated {
            // Let the pressure reservoir and syllabic stress carry the
            // envelope. Avoid a fixed modulation unrelated to articulation.
            dynamics = 0.94 + 0.15 * sonority;
        }
        if flow_pulse {
            let accent = weight(|p| matches!(p, "ə" | "j" | "w" | "ɥ"));
            dynamics *= 1. - 0.13 * accent;
        }
        let span = plan.spans[i];
        if plan.spans.get(i + 1).is_none_or(|s| s.phone == "sil") {
            let left = (span.end as f64 - n as f64) / SR;
            let hold = self.register.support * sonority;
            dynamics *= 0.42 + 0.58 * ease(left / mix(0.084, 0.030, hold));
        }
        gain *= drive * (0.83 + 0.17 * outlet) * plan.intent.intensity as f64 * 0.72 * dynamics;
        if gain == 0. {
            return;
        }
        let stretch = plan.identity.tract_scale as f64
            * (1. + 0.022 * g.rounding as f64 - 0.02 * g.jaw as f64 + 0.012 * g.back as f64
                - 0.014 * g.blade as f64);
        let locus = |p: &str| match p {
            "p" | "b" | "m" => [250., 950., 2460.],
            "t" | "d" | "n" => [275., 1800., 2930.],
            "k" | "ɡ" | "g" => [320., 2100., 2550.],
            _ => crate::tract::target(p).unwrap().poles.map(f64::from),
        };
        // A compound glide must evolve even during the approach from
        // a neighbour. Otherwise the /a/ abruptly changes back into /w/.
        let poles_at = |x: Gesture| {
            let poles = locus(x.phone);
            if let Some((_, u)) = x.glide {
                let w = locus("w");
                std::array::from_fn(|j| mix(w[j], poles[j], u))
            } else {
                poles
            }
        };
        let l = poles_at(a);
        let r = poles_at(b);
        let poles: [f64; 3] = std::array::from_fn(|j| mix(l[j], r[j], t));
        let cavity = self.cavities.map(|(strength, model)| {
            let tract = resonance::Tract::new(
                g,
                poles,
                if model == Cavities::Oral {
                    0.
                } else {
                    f64::from(y.velum)
                },
                f64::from(plan.identity.tract_scale),
            );
            // Tongue contact and release are already in the stop path.
            // A turbulent jet downstream of the constriction does not pass
            // through the whole tract. A whispered nucleus still does.
            let weight = strength * (1. - closure) * (1. - hiss);
            gain *= mix(1., tract.opening(), weight);
            let reference = (model == Cavities::Relative)
                .then(|| resonance::Tract::nominal(poles, f64::from(plan.identity.tract_scale)));
            (tract, weight, reference)
        });
        let slope = period
            .filter(|_| self.flow_spectrum > 0. && sonority > 0.)
            .map(|(duration, _)| {
                (
                    duration / SR,
                    self.flow_spectrum * sonority * resonance::flow_tilt(&self.frames, n, duration),
                )
            });
        let focus = k.focus * (1. - hiss) * (1. - 0.66 * y.velum as f64);
        let air_weight = self.modulated_air * sonority;
        // The tract envelope already carries a spectral tilt. Reduce the
        // second propagation loss only for the existing aspirated flow.
        let breath_path = self.register.radiation * air_weight;
        // A turbulent structure convected over length L retains a
        // correlation time L/u. u² = 2 Δp / ρ. Evaluate the one-pole
        // power ratio without dividing by the velocity at closure.
        let jet = if period.is_none() && self.eddy_length_m > 0. && sonority > 0. {
            let state = self.body[n];
            Some((
                2. * state.transglottal_pa / 1.2,
                sonority * state.oscillation,
            ))
        } else {
            None
        };
        let mut re = [0.; N];
        let mut im = [0.; N];
        let mut periodic = [0.; N / 2 + 1];
        let mut energy = 0.;
        let mut total = 0.;
        // A more posterior constriction leaves a longer front cavity.
        // Anticipate the upcoming vowel's F2 and the lip gesture in People.
        let dorsal = if self.tract_release && span.phone == "k" {
            let next_f2 = plan.spans.get(i + 1).map_or(1800., |s| locus(s.phone)[1]);
            let center = 1150. + 0.63 * next_f2 - 460. * f64::from(g.rounding).clamp(0., 1.);
            Some(center.clamp(1250., 2850.))
        } else {
            None
        };
        for (j, h) in re.iter_mut().enumerate().take(N / 2 + 1) {
            let f = j as f64 * SR / N as f64;
            let source_hz = moving_jet.as_ref().map_or(f, |jet| jet.frequency(f));
            let hz = source_hz * stretch;
            let band = |x: Gesture| {
                let mut v = db_at(x.shape, hz, x.phase);
                if let Some((w, u)) = x.glide {
                    v = mix(db_at(w, hz, x.phase), v, u);
                }
                if stop(x.phone) {
                    let center = match x.phone {
                        "p" | "b" => 910.,
                        "k" => dorsal.unwrap_or(2380.),
                        "ɡ" | "g" => 2380.,
                        _ => 5850.,
                    };
                    let width = if x.phone == "k" && dorsal.is_some() {
                        430.
                    } else {
                        950.
                    };
                    let white = -3.0 - 14. * (((hz - center) / width).powi(2) + 1.).log10();
                    v = mix(
                        v,
                        white,
                        if voiced(x.phone) && !accented {
                            0.65 * x.burst
                        } else {
                            x.burst
                        },
                    );
                }
                v
            };
            let resonance = |j: usize, width: f64| 1. / (1. + ((hz - poles[j]) / width).powi(2));
            let formants =
                0.85 * resonance(0, 123.) + 1.25 * resonance(1, 151.) + 0.82 * resonance(2, 175.);
            let mut response = mix(band(a), band(b), t);
            if let Some((db, w)) = shape {
                let x = (hz / 75. - 0.5).clamp(0., 158.9999);
                response = mix(
                    response,
                    mix(db[x as usize], db[x as usize + 1], x.fract()),
                    if accented { w * (1. - release) } else { w },
                );
            }
            let accent = if let Some((tract, weight, reference)) = cavity
                && f < 4400.
            {
                let amount = weight * (1. - ease((f - 3400.) / 1000.));
                let transfer = tract.db(f);
                let body = if let Some(rest) = reference {
                    focus * formants + (transfer - rest.db(f)).clamp(-12., 12.)
                } else {
                    (0.42 + 0.035 * k.focus) * transfer.clamp(-18., 16.)
                };
                mix(focus * formants, body, amount)
            } else {
                focus * formants
            };
            let db = response * k.contrast + k.tilt * ((f + 300.) / 1000.).log2()
                - hiss * 5.2 * ease((f - 2200.) / 4700.)
                + accent
                + moving_modes.map_or(0., |m| m.db(hz));
            // Smoothly hand back to the broadband pressure envelope by
            // H2. Leave the residual and higher partials to the tract.
            let db = if let Some((cycle, tilt)) = slope {
                db + tilt * ease(2. - f * cycle)
            } else {
                db
            };
            let mag = amp(db) * ease((f - 45.) / 110.) * (1. - ease((source_hz - 10200.) / 1600.));
            let turb = (0.045 * k.breath
                + 0.85 * ease((f - 2700.) / 3800.)
                + hiss * ease((f - 360.) / 1600.))
            .min(1.);
            let mut coherence = voice * (1. - turb * turb);
            if let Some((section, w)) = &transition
                && !plan.intent.whisper
                && (self.connected || !stop(plan.spans[i].phone))
            {
                // A diphone statistic cannot open stationary folds.
                let source = if self.connected {
                    ease(voice) * (1. - closure)
                } else {
                    1.
                };
                coherence = mix(
                    coherence,
                    ((section.periodicity - 0.23) / 0.70).clamp(0., 1.) * (1. - turb * turb),
                    w * source
                        * if flow_pulse {
                            0.58 * (1. - 0.8 * sonority)
                        } else {
                            0.58
                        },
                );
            }
            // The diphone cannot restore periodic energy below onset.
            if let Some(b) = self.body.get(n) {
                coherence *= b.oscillation.powi(2);
            }
            // A finite return time limits the number of phase-locked
            // harmonics. Redistribute only within the pre-existing energy
            // budget of a voiced sonorant, never across articulation classes.
            if air_weight > 0. {
                coherence *= 1. - 0.60 * air_weight * ease((f - 950.) / 3200.);
                coherence *= 1. - 0.62 * breath_path * ease((f - 2250.) / 2000.);
            }
            let pow = mag * mag;
            // The jet is not a second glottis. A noisy observation at a
            // diphone centre may also come from a moving formant. Reduce
            // stochastic pressure on sonorants, retaining the release and
            // the whispered path. Losses apply BEFORE radiation and after
            // the energy budget so normalization cannot undo them.
            let mut transmission = 1.;
            if separated {
                let upper = ease((f - 1800.) / 1600.);
                let middle = upper * (1. - ease((f - 5000.) / 4000.));
                let loss_db = sonority * (if accented { 5. } else { 3. }) * upper
                    + hiss * (1. + 1.5 * upper)
                    + sibilance * 5. * middle
                    - if flow_pulse {
                        1.9 * sibilance * ease((f - 7200.) / 2200.)
                    } else {
                        0.
                    };
                transmission = amp(-2. * loss_db);
                if period.is_none() {
                    let scatter = breath_path * ease((f - 1950.) / 2100.);
                    transmission *= (1. - 0.4 * sonority * (1. - scatter)).powi(2);
                    if scatter > 0. {
                        transmission *= amp(2. * scatter * sonority * 5. * upper);
                    }
                    if self.aspiration {
                        transmission *=
                            continuity::aspiration_power(f, f64::from(y.f0_hz), sonority);
                    }
                }
            }
            if let Some((speed_squared, weight)) = jet
                && f > 0.
            {
                let w = TAU * f * self.eddy_length_m;
                let power = if speed_squared > 0. {
                    speed_squared / (speed_squared + w * w)
                } else {
                    0.
                };
                transmission *= mix(1., power, weight);
            }
            let transfer = pow * transmission;
            let share = if period.is_some() {
                coherence
            } else {
                1. - coherence
            };
            let mut emitted = transfer * share;
            if period.is_some() && self.coupling.margin_lag_s > 0. {
                // Partial loss of synchronous radiation when the two
                // margins move out of phase. The envelopes already include
                // the mean slope, so preserve the low partials.
                let wt = TAU * f * self.coupling.margin_lag_s;
                emitted *= 1. - 0.55 * sonority * wt * wt / (1. + wt * wt);
            }
            if self.tract_phase && period.is_some() {
                periodic[j] = emitted.sqrt();
                *h = transfer;
            } else {
                *h = emitted;
            }
            total += pow;
            energy += emitted;
        }
        if energy <= 1e-14 || total <= 1e-14 {
            return;
        }
        let anticipation = if flow_pulse { N / 4 } else { 0 };
        let base = if let Some((duration, lag)) = period {
            // Minimum phase transfer from the real cepstrum, then fractional
            // closure delay. A pulse has energy proportional to its period.
            for j in 0..=N / 2 {
                re[j] = 0.5 * re[j].max(1e-12).ln();
                if j > 0 {
                    re[N - j] = re[j];
                }
            }
            forward_fft(&mut re, &mut im).unwrap();
            for (j, x) in re.iter_mut().enumerate() {
                *x *= (if j == 0 || j == N / 2 {
                    1.
                } else if j < N / 2 {
                    2.
                } else {
                    0.
                }) / N as f64;
            }
            im.fill(0.);
            forward_fft(&mut re, &mut im).unwrap();
            let phase = flow_pulse.then(|| self.pulse(n, duration, lag));
            for j in 0..=N / 2 {
                let mag = if self.tract_phase {
                    periodic[j]
                } else {
                    re[j].exp()
                };
                let w = TAU * j as f64 / N as f64;
                let angle = match &phase {
                    Some(p) => {
                        // The derivative estimated at j - 1/2 is stored at j.
                        // Advance by half a sample in the new margin model.
                        let shift = if self.flow_anchor || self.coupling.margin_lag_s > 0. {
                            -0.5
                        } else if self.fractional {
                            0.5
                        } else {
                            0.
                        };
                        im[j] + p[j] - w * (anticipation as f64 + shift)
                    }
                    None => {
                        let delay = if self.fractional { lag - 1. } else { lag };
                        im[j] - TAU * j as f64 * delay / N as f64
                    }
                };
                let (s, c) = angle.sin_cos();
                re[j] = mag * c;
                im[j] = mag * s;
            }
            gain * (duration / (N as f64 * 2. * total)).sqrt()
        } else {
            for j in 1..N / 2 {
                *rng ^= *rng << 13;
                *rng ^= *rng >> 17;
                *rng ^= *rng << 5;
                let (s, c) = (TAU * *rng as f64 / u32::MAX as f64).sin_cos();
                let mag = re[j].sqrt();
                re[j] = mag * c;
                im[j] = mag * s;
            }
            gain / (3. * total).sqrt()
        };
        for j in 1..N / 2 {
            re[N - j] = re[j];
            im[N - j] = -im[j];
        }
        forward_fft(&mut im, &mut re).unwrap();
        for (j, v) in re.into_iter().enumerate() {
            let (dst, w) = if period.is_some() {
                let attack = if flow_pulse { ease(j as f64 / 80.) } else { 1. };
                (
                    (n + j).wrapping_sub(anticipation),
                    attack * (1. - ease((j as f64 / N as f64 - 0.75) * 4.)),
                )
            } else {
                (
                    (n + j).wrapping_sub(N / 2),
                    0.5 - 0.5 * (TAU * j as f64 / N as f64).cos(),
                )
            };
            if let Some(out) = pcm.get_mut(dst) {
                let mut part = base * w * v;
                if air_weight > 0. && period.is_none() {
                    // Apply at the receiving sample of this aspiration
                    // contribution, not once per 256-sample noise frame.
                    let state = self.body[dst];
                    let flow = f64::from(self.frames[dst].1.flow_m3_s);
                    let opening = (flow / 0.00025).clamp(0., 1.5);
                    let gate = 0.28 + 1.23 * opening.sqrt();
                    part *= mix(1., gate, air_weight * state.oscillation);
                }
                *out += part
            }
        }
    }

    // Each plan gets one deterministic noise stream, shared across
    // solver trials. Otherwise distinct phrases can replay identical
    // fricative noise when their onsets align on the hop grid.
    fn turbulence_seed(&self) -> u32 {
        let seed = self.plan.identity.seed;
        if !self.connected {
            return seed;
        }
        self.plan
            .spans
            .iter()
            .fold(seed, |h, s| {
                (h ^ s.len()).wrapping_mul(16_777_619).rotate_left(11)
            })
            .max(1)
    }

    /// One set of controls per span, with continuous interpolation near
    /// boundaries. Overshooting full scale is an error before quantisation.
    pub fn render(&self, profiles: &[Profile]) -> Result<Vec<i16>, Error> {
        let plan = self.plan;
        if profiles.len() != plan.spans.len() || profiles.iter().any(|k| !k.valid()) {
            return Err(Error::Control);
        }
        let mut rng = self.turbulence_seed();
        let mut i = 0;
        let mut pcm = vec![0.; self.frames.len()];
        let mut pulses = self.closures.iter().peekable();
        for n in 0..self.frames.len() {
            if n >= plan.spans[i].end as usize {
                i += 1
            }
            let mut k = profiles[i];
            for j in [i.checked_sub(1), Some(i)].into_iter().flatten() {
                if let Some(&next) = profiles.get(j + 1) {
                    let r = 0.5 * plan.spans[j].len().min(plan.spans[j + 1].len()) as f64;
                    let d = n as f64 - plan.spans[j].end as f64;
                    if d.abs() < r {
                        k = profiles[j].blend(next, ease(0.5 + 0.5 * d / r));
                    }
                }
            }
            if pulses.peek().is_some_and(|p| p.0 == n) {
                let &(_, duration, lag) = pulses.next().unwrap();
                self.response(n, i, k, Some((duration, lag)), &mut rng, &mut pcm)
            }
            if n % H == 0 {
                self.response(n, i, k, None, &mut rng, &mut pcm)
            }
        }
        self.radiate_outlets(profiles, &mut pcm);
        let mut out = Vec::with_capacity(pcm.len());
        for (i, s) in plan.spans.iter().enumerate() {
            for n in s.first..s.end {
                let mut v = pcm[n as usize];
                if s.phone == "sil" {
                    v = 0.
                }
                if i == 0 || plan.spans[i - 1].phone == "sil" {
                    v *= ease((n - s.first) as f64 / 280.)
                }
                if i + 1 == plan.spans.len() || plan.spans[i + 1].phone == "sil" {
                    v *= ease((s.end - n - 1) as f64 / 390.)
                }
                if !v.is_finite() || v.abs() >= 0.9999 {
                    return Err(Error::Signal);
                }
                out.push((v * 32768.).round() as i16);
            }
        }
        Ok(out)
    }
}
