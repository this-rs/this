//! Reduced, explicitly parameterized expiratory and fold mechanics.
//! A liter of available speech air means 0.001 m³ above the usable
//! minimum. No calibration of acoustic power or listener loudness.
use crate::{Error, RATE};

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
}

pub(crate) struct Breathing {
    body: Body,
    pub state: Physiology,
    activation: f64,
}
impl Breathing {
    pub fn new(body: Body) -> Self {
        Self {
            body,
            activation: 0.,
            state: Physiology {
                available_m3: body.initial_fraction * body.reserve_m3,
                ..Physiology::default()
            },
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
        s.transglottal_pa = dp;
        s.tension_n = b.linear_mass_kg_m * (2. * b.fold_length_m * f64::from(pitch)).powi(2);
        // Leakage continues through partially adducted folds below onset.
        // A whispered glottis has a stationary gap and no periodic motion.
        let v = f64::from(voicing);
        let area = if rest {
            0.
        } else {
            1.2e-5
                * (b.fold_length_m / Body::default().fold_length_m)
                * (v * s.oscillation * f64::from(opening) + (1. - v) * 0.57 + 0.035)
        };
        let velocity = (2. * dp / 1.2).sqrt();
        let flow = (area * velocity).min(s.available_m3 * rate) as f32;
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
