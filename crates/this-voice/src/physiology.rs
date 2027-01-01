//! Reduced, explicitly parameterized expiratory and fold mechanics.
//! A liter of available speech air means 0.001 m³ above the usable
//! minimum. No calibration of acoustic power or listener loudness.
use crate::{Error, RATE, subglottal::Trachea};

/// Optional internal load and lag of the upper fold margin. Zero lag and
/// an absent airway preserve the original finite-reserve source.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Coupling {
    /// Effective one-way distance to a compliant termination, 0.09–0.22 m.
    pub airway_m: Option<f64>,
    /// Relaxation time of the second margin in seconds, up to 0.8 ms.
    pub margin_lag_s: f64,
    /// Fractional standard deviation of motor frequency before soft
    /// limiting. Fluctuations are correlated over a few cycles. No PCM
    /// noise is injected and no pitch perturbation is applied in whisper.
    pub motor_variation: f64,
}
impl Coupling {
    pub(crate) fn validate(self) -> Result<Self, Error> {
        if !(0. ..=0.02).contains(&self.motor_variation)
            || self.airway_m.is_some_and(|x| !(0.09..=0.22).contains(&x))
            || !(0. ..=0.0008).contains(&self.margin_lag_s)
        {
            return Err(Error::Control);
        }
        Ok(self)
    }
}

/// Independent effective parameters, never inferred from face or gender.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// Usable expiratory reserve, excluding residual lung volume.
    pub reserve_m3: f64,
    pub initial_fraction: f64,
    pub fold_length_m: f64,
    /// Vibrating tissue per unit length of one fold.
    pub linear_mass_kg_m: f64,
    /// Approximate differential pressure for oscillation onset.
    pub threshold_pa: f64,
}
impl Default for Body {
    fn default() -> Self {
        Self {
            reserve_m3: 0.0018,
            initial_fraction: 0.85,
            fold_length_m: 0.014,
            linear_mass_kg_m: 0.008,
            threshold_pa: 185.,
        }
    }
}
impl Body {
    /// The controller sends the same longitudinal force for a given
    /// motor command. The first transverse mode has f = sqrt(T/μ)/(2L).
    /// This string approximation omits tissue layers and collision.
    pub(crate) fn frequency_ratio(self) -> Result<f64, Error> {
        if !(0.0003..=0.005).contains(&self.reserve_m3)
            || !(0. ..=1.).contains(&self.initial_fraction)
            || !(0.009..=0.021).contains(&self.fold_length_m)
            || !(0.004..=0.018).contains(&self.linear_mass_kg_m)
            || !(80. ..=550.).contains(&self.threshold_pa)
        {
            return Err(Error::Control);
        }
        let base = Self::default();
        let k = base.fold_length_m / self.fold_length_m
            * (base.linear_mass_kg_m / self.linear_mass_kg_m).sqrt();
        // Keep the existing closure estimator within its operating band.
        if !(0.72..=1.28).contains(&k) {
            return Err(Error::Control);
        }
        Ok(k)
    }
}

/// End-of-sample observations. The glottal area is separate from the
/// oral opening in Sample. The two velocities have different directions.
#[derive(Clone, Copy, Debug, Default)]
pub struct Physiology {
    pub available_m3: f64,
    pub inspired_m3_s: f64,
    pub transglottal_pa: f64,
    pub glottal_m2: f64,
    pub oscillation: f64,
    pub tension_n: f64,
    /// Cumulative work of the pressure drop across the glottis.
    pub work_j: f64,
    /// Fluctuating oral pressure just above the glottis (Pa).
    pub oral_ac_pa: f64,
}

pub(crate) struct Breathing {
    pub folds: Option<crate::vibration::Folds>,
    body: Body,
    pub state: Physiology,
    activation: f64,
    tube: Option<Trachea>,
    pub oral: Option<(crate::oral_load::OralLoad, f64)>,
    top: f64,
    follow: f64,
    variation: f64,
    fluctuation: f64,
    mobility: f64,
    decay: f64,
    strain: f64,
    recoil: f64,
}
impl Breathing {
    pub fn new((body, coupling): (Body, Coupling), mobility: f64, relaxation_s: f64) -> Self {
        Self {
            body,
            activation: 0.,
            folds: None,
            mobility,
            decay: (-1. / (relaxation_s * f64::from(RATE))).exp(),
            strain: 0.,
            recoil: 0.,
            variation: coupling.motor_variation,
            fluctuation: 0.,
            oral: None,
            tube: coupling.airway_m.map(Trachea::new),
            top: 0.,
            follow: if coupling.margin_lag_s == 0. {
                1.
            } else {
                1. - (-1. / (f64::from(RATE) * coupling.margin_lag_s)).exp()
            },
            state: Physiology {
                available_m3: body.initial_fraction * body.reserve_m3,
                ..Physiology::default()
            },
        }
    }
    /// Correlated motor drive from the existing unit-uniform turbulent
    /// process. One pole of 7 ms, normalized by its integrated power.
    /// The flutter is an effective perturbation, not another oscillator.
    pub fn frequency(&mut self, pitch: f32, noise: f32) -> f32 {
        if self.mobility > 0. {
            // A filtered motor drive for transverse strain. A second pole
            // smooths changes in area within a cycle. The same seeded
            // excitation also perturbs tension, without adding PCM noise.
            let a = self.decay;
            self.strain = a * self.strain + (3. * (1. - a * a)).sqrt() * f64::from(noise);
            self.recoil += (self.strain - self.recoil) * (1. - a);
        }
        if self.variation == 0. {
            return pitch;
        }
        let a = (-1. / (0.007 * f64::from(RATE))).exp();
        self.fluctuation = a * self.fluctuation + (3. * (1. - a * a)).sqrt() * f64::from(noise);
        let x = 2.5 * (self.fluctuation / 2.5).tanh() * self.variation * self.state.oscillation;
        (f64::from(pitch) * (1. + x)) as f32
    }
    pub fn pressure(&self, base: f32, delta: f32) -> f32 {
        if self.tube.is_some() {
            base - delta + self.state.transglottal_pa as f32
        } else {
            base
        }
    }
    pub fn effort(&self, command: f32) -> f32 {
        // Partial muscular compensation for reduced elastic recoil.
        let fill = self.state.available_m3 / self.body.reserve_m3;
        let x = (fill / 0.15).min(1.);
        (f64::from(command) * (0.72 + 0.33 * fill) * x * x * (3. - 2. * x)) as f32
    }
    pub fn advance(
        &mut self,
        delta: f32,
        pitch: f32,
        voicing: f32,
        opening: f32,
        rest: bool,
        inhale: bool,
    ) -> f32 {
        let rate = f64::from(RATE);
        let dp = f64::from(delta);
        let s = &mut self.state;
        let b = self.body;
        // A brief closure is not an inspiration. A designated long
        // silent span permits recharge with a finite inspiratory flow.
        s.inspired_m3_s = if inhale {
            ((b.reserve_m3 - s.available_m3) / 0.38).clamp(0., 0.0018)
        } else {
            0.
        };
        let fraction = (s.available_m3 / b.reserve_m3).clamp(0., 1.);
        let gate = ((dp - b.threshold_pa) / 190.).clamp(0., 1.);
        let drive = gate * gate * (3. - 2. * gate);
        self.activation += (drive - self.activation) * (1. - (-1. / (rate * 0.006)).exp());
        s.oscillation = if rest || voicing <= 0. || fraction == 0. {
            0.
        } else {
            self.activation
        };

        s.tension_n = b.linear_mass_kg_m * (2. * b.fold_length_m * f64::from(pitch)).powi(2);
        // Leakage continues through partially adducted folds below onset.
        // A whispered glottis has a stationary gap and no periodic motion.
        let v = f64::from(voicing);
        let area = if let Some(folds) = &mut self.folds {
            // Previous resolved load includes the returning tracheal wave.
            let adduction = if rest || fraction == 0. { 0. } else { v };
            let (area, strength) = folds.step(b, s.tension_n, s.transglottal_pa, adduction);
            s.oscillation = strength;
            let leak = 1.2e-5 * (b.fold_length_m / Body::default().fold_length_m);
            if rest {
                0.
            } else if folds.tissue.abduction_m > 0. {
                area + leak * 0.035
            } else {
                area * v + leak * ((1. - v) * 0.57 + 0.035)
            }
        } else {
            // Two moving margins, with a damped upper margin driven by
            // the lower one. The opening is their series constriction,
            // normalized to preserve a sustained equal opening.
            let lower = if rest || v == 0. {
                0.
            } else {
                f64::from(opening)
            };
            let aperture = if self.follow == 1. {
                lower
            } else {
                self.top += self.follow * (lower - self.top);
                let sum = lower + self.top;
                if sum <= 0. {
                    0.
                } else {
                    2. * lower * self.top / sum
                }
            };
            // Effective pressure loading and motor strain vary the
            // excursion of the compliant edge. Preserve complete closures.
            let aperture = if self.mobility > 0. && aperture > 0. {
                let load = (dp / 600.).clamp(0., 1.6).sqrt();
                let transverse = (0.35 * (load - 1.) - 0.09 * self.recoil).clamp(-0.2, 0.16);
                aperture * (1. + self.mobility * transverse)
            } else {
                aperture
            };
            if rest {
                0.
            } else {
                1.2e-5
                    * (b.fold_length_m / Body::default().fold_length_m)
                    * (v * s.oscillation * aperture + (1. - v) * 0.57 + 0.035)
            }
        };
        let limit = s.available_m3 * rate;
        let (dp, flow) = if let Some(tube) = &mut self.tube {
            if let Some((oral, _)) = &mut self.oral {
                let (p, q) = tube.step_with_port(dp, area, limit, oral.port());
                s.oral_ac_pa = oral.accept(q);
                (p, q)
            } else {
                tube.step(dp, area, limit)
            }
        } else {
            (dp, (area * (2. * dp / 1.2).sqrt()).min(limit))
        };
        s.transglottal_pa = dp;
        let velocity = (2. * dp / 1.2).sqrt();
        let flow = flow as f32;
        // Integrate exactly the flow exposed on this sample clock.
        s.glottal_m2 = if velocity > 0. {
            f64::from(flow) / velocity
        } else {
            area
        };
        s.available_m3 =
            (s.available_m3 + (s.inspired_m3_s - f64::from(flow)) / rate).clamp(0., b.reserve_m3);
        s.work_j += dp * f64::from(flow) / rate;
        flow
    }
}
