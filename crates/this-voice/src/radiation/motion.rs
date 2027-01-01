//! Reduced controls for the anterior cavity and the glottal source.
//! A single trajectory feeds every profile in the acoustic search.
use super::{Coupling, Error, Geometry, SR, ease, mix};

/// Optional controls on a coupled capture. Zero strengths reproduce the
/// original coupling. The two effects can be probed independently.
#[derive(Clone, Copy, Debug, Default)]
pub struct SourceMotion {
    pub coupling: Coupling,
    /// Blend a moving front cavity into the turbulent sibilant (0..=1).
    pub jet: f64,
    /// Vary the vibrating area and source strength on voiced cycles (0..=1).
    pub fold: f64,
    /// Effective time constant of the transverse response, 1..=12 ms.
    /// None uses the conservative 4 ms response.
    pub relaxation_s: Option<f64>,
}
impl From<Coupling> for SourceMotion {
    fn from(coupling: Coupling) -> Self {
        Self {
            coupling,
            ..Self::default()
        }
    }
}
impl SourceMotion {
    pub(super) fn validate(self) -> Result<Self, Error> {
        self.coupling.validate()?;
        if self
            .relaxation_s
            .is_some_and(|x| !(0.001..=0.012).contains(&x))
            || !(0. ..=1.).contains(&self.jet)
            || !(0. ..=1.).contains(&self.fold)
        {
            return Err(Error::Control);
        }
        Ok(self)
    }
}

/// Dimensionless extent of the contracted jet. It takes time to establish
/// a groove and it survives brief changes from voiced to unvoiced flow.
#[derive(Default)]
pub(super) struct Groove {
    formed: f64,
}
impl Groove {
    pub(super) fn advance(&mut self, phone: &str, g: Geometry, pressure: f32) -> f32 {
        let target = if matches!(phone, "s" | "z" | "ʃ" | "ʒ") {
            let tongue = (g.blade + 0.6 * g.tip).clamp(0., 1.);
            let loading = (f64::from(pressure) / 650.).clamp(0., 1.).sqrt();
            loading * (0.55 + 0.45 * ease(f64::from(tongue) / 0.55))
        } else {
            0.
        };
        let tau = if target > self.formed { 0.019 } else { 0.012 };
        self.formed += (target - self.formed) * (1. - (-1. / (SR * tau)).exp());
        self.formed as f32
    }
}
pub(super) struct Jet {
    pub(super) scale: f64,
    pub gain: f64,
}
impl Jet {
    /// Resonances of the small cavity downstream of a constriction
    /// scale approximately as 1/length. Use a ratio to the population
    /// envelope, which already carries the place of articulation.
    pub fn new(g: Geometry, formed: f64, alveolar: f64, postalveolar: f64, strength: f64) -> Self {
        let weight = strength * (alveolar + postalveolar);
        let extension = f64::from(g.rounding.clamp(0., 1.));
        let nominal = mix(
            0.016,
            0.009,
            alveolar / (alveolar + postalveolar).max(1e-12),
        );
        let length = nominal * (1.15 - 0.36 * formed) + 0.0015 * extension;
        let scale = mix(1., (nominal / length).clamp(0.83, 1.26), weight);
        Self {
            scale,
            gain: mix(1., 0.65 + 0.47 * formed, weight),
        }
    }
    /// Keep vowel transitions and low-frequency voicing anchored. Move
    /// the upper edge with the envelope, including its smooth roll-off.
    pub fn frequency(&self, f: f64) -> f64 {
        mix(f, f / self.scale, ease((f - 1700.) / 2600.))
    }
}
