//! Reduced first transverse mode of the two folds. The delayed superior
//! edge makes the channel more convergent on opening than on closing.
//! Differential pressure can therefore do positive work over a cycle.
use crate::{Error, RATE, physiology::Body};
use std::f64::consts::PI;
mod response;
use response::Response;

/// Tension controls stiffness. Area and contact times have no phase input.
#[derive(Clone, Copy, Debug)]
pub struct Tissue {
    /// Modal damping ratio without aerodynamic energy transfer.
    pub damping: f64,
    /// Abducted half-gap at rest in metres. Zero isolates the pressure
    /// mode with a parallel leak instead of moving the rest position.
    pub abduction_m: f64,
    /// Length scale for saturation of the pressure asymmetry, in metres.
    pub excursion_m: f64,
    /// Relaxation of the upper margin (0.15–0.50 ms).
    pub transit_s: f64,
}
impl Default for Tissue {
    fn default() -> Self {
        Self {
            damping: 0.13,
            abduction_m: 0.000245,
            excursion_m: 0.000245,
            transit_s: 0.00029,
        }
    }
}
impl Tissue {
    pub(crate) fn validate(self) -> Result<Self, Error> {
        if !(0. ..=0.00045).contains(&self.abduction_m)
            || !(0.06..=0.20).contains(&self.damping)
            || !(0.00012..=0.00035).contains(&self.excursion_m)
            || !(0.00015..=0.00050).contains(&self.transit_s)
        {
            return Err(Error::Control);
        }
        Ok(self)
    }
}

/// Independent dimensionless activation controls, both in [0,1].
/// The zero setting preserves the self-excited reference.
#[derive(Clone, Copy, Debug, Default)]
pub struct Adaptation {
    /// Reversible pressure, traction and contact adaptation.
    pub load: f64,
    /// Change in longitudinal recruitment through abduction and release.
    pub recruitment: f64,
    /// Persistence of abduction through a following uvular constriction.
    pub carry: f64,
}

/// One edge relative to the midline. Negative values denote compression.
#[derive(Clone, Copy, Debug, Default)]
pub struct FoldState {
    pub lower_m: f64,
    pub upper_m: f64,
    pub velocity_m_s: f64,
    pub equilibrium_m: f64,
    /// Actual longitudinal force used in this sample's mode, in newtons.
    pub effective_tension_n: f64,
    /// Actual relaxation time of the superior margin, in seconds.
    pub transit_s: f64,
    /// Viscous collision loss for one fold's first mode this sample.
    /// Excludes reversible contact spring energy and respiratory work.
    pub contact_work_j: f64,
    /// Samples between the last two eligible descending crossings.
    pub period: Option<f64>,
    /// Fraction of this sample interval at which the lower edge crossed
    /// its loaded equilibrium on closing. Only on completed cycles.
    pub crossing: Option<f64>,
}
pub(crate) struct Folds {
    pub tissue: Tissue,
    pub state: FoldState,
    response: Option<Response>,
    recruitment: Option<response::Recruitment>,
    load: f64,
    previous: Option<f64>,
    sample: u32,
}
impl Folds {
    pub fn new(tissue: Tissue) -> Self {
        Self {
            tissue,
            state: FoldState {
                lower_m: tissue.abduction_m,
                upper_m: tissue.abduction_m,
                equilibrium_m: tissue.abduction_m,
                transit_s: tissue.transit_s,
                ..FoldState::default()
            },
            response: None,
            recruitment: None,
            load: 0.,
            previous: None,
            sample: 0,
        }
    }
    /// Caller validates amount in [0, 1]. Zero bypasses every response filter.
    pub(crate) fn with_response(mut self, amount: f64) -> Self {
        assert!((0. ..=1.).contains(&amount));
        self.response = (amount > 0.).then(|| Response::new(amount));
        self
    }

    pub(crate) fn with_recruitment(mut self, amount: f64) -> Self {
        self.recruitment = (amount > 0.).then(|| response::Recruitment::new(amount));
        self
    }

    pub fn step(&mut self, body: Body, tension: f64, pa: f64, adduction: f64) -> (f64, f64) {
        let s = &mut self.state;
        let dt = 1. / f64::from(RATE);
        let tension = match &mut self.recruitment {
            Some(state) => tension * state.step(adduction),
            None => tension,
        };
        let (tension, tau) = if let Some(response) = &mut self.response {
            response.advance(
                body,
                self.tissue,
                tension,
                self.load,
                s.contact_work_j,
                adduction,
            )
        } else {
            (tension, self.tissue.transit_s)
        };
        s.effective_tension_n = tension;
        s.transit_s = tau;
        s.contact_work_j = 0.;
        let omega = PI / body.fold_length_m * (tension / body.linear_mass_kg_m).sqrt();
        let k = omega * omega;
        let c = 2. * self.tissue.damping * omega;
        let old = s.lower_m - s.equilibrium_m;
        let abducted = self.tissue.abduction_m * (1. - adduction);
        // A partly open channel can already sustain oscillation. The
        // mechanical gap and transfer of pressure need not be linear.
        let adduction = if self.tissue.abduction_m > 0. {
            1. - (1. - adduction).powi(3)
        } else {
            adduction
        };
        self.load += (pa * adduction - self.load) * (1. - (-dt / 0.0015).exp());
        let p = self.load.max(0.);
        // Mean distension starts the motion on a pressure ramp. The
        // small-signal gain compensates the one-pole margin lag near
        // resonance. Threshold is approximate under contact and load.
        s.equilibrium_m = abducted + 0.00015 * p / (230. + p);
        let gain = c * (1. + (omega * tau).powi(2)) / tau * (p / body.threshold_pa).min(4.5);
        let h = dt / 2.;
        let follow = 1. - (-h / tau).exp();
        for _ in 0..2 {
            let x = s.lower_m - s.equilibrium_m;
            let v = s.velocity_m_s;
            let a2 = x * x + v * v / k;
            let split = (s.lower_m - s.upper_m) / (1. + a2 / self.tissue.excursion_m.powi(2));
            let penetration = (-s.lower_m).max(0.);
            if penetration > 0. {
                // Integrate m*c*v² over the same two substeps as contact.
                // A sinusoidal first mode has half the fold's total mass.
                let mass = 0.5 * body.linear_mass_kg_m * body.fold_length_m;
                s.contact_work_j += mass * 0.045 * omega * v * v * h;
            }
            let contact = 0.37 * k * penetration
                - if penetration > 0. {
                    0.045 * omega * v
                } else {
                    0.
                };
            // Semi-implicit velocity and position. Pressure pushes out
            // while opening and in while closing.
            let accel = -k * x - c * v + contact + adduction * gain * split;
            s.velocity_m_s += h * accel;
            s.lower_m += h * s.velocity_m_s;
            s.upper_m += follow * (s.lower_m - s.upper_m);
        }
        let x = s.lower_m - s.equilibrium_m;
        let displacement = (x * x + s.velocity_m_s.powi(2) / k).sqrt();
        let active = adduction > 0.1 && p > body.threshold_pa && displacement > 0.000040;
        let time = f64::from(self.sample);
        s.crossing = None;
        if !active
            || self
                .previous
                .is_some_and(|t| time - t > f64::from(RATE) / 55.)
        {
            self.previous = None;
            s.period = None;
        }
        if active && old > 0. && x <= 0. && s.velocity_m_s < 0. {
            let fraction = old / (old - x);
            let at = time + fraction;
            if let Some(t) = self.previous {
                let period = at - t;
                if (f64::from(RATE) / 650. ..=f64::from(RATE) / 55.).contains(&period) {
                    s.period = Some(period);
                    s.crossing = Some(fraction);
                } else {
                    s.period = None;
                }
            }
            self.previous = Some(at);
        }
        self.sample += 1;
        let a = s.lower_m.max(0.);
        let b = s.upper_m.max(0.);
        let gap = if a + b > 0. { 4. * a * b / (a + b) } else { 0. };
        let strength = if s.period.is_some() {
            (displacement / 0.000205).min(1.)
        } else {
            0.
        };
        (gap * body.fold_length_m, strength)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hold(f: &mut Folds, p: f64, hz: f64, count: u32) -> (Vec<f64>, usize, f64) {
        let body = Body::default();
        let t = body.linear_mass_kg_m * (2. * body.fold_length_m * hz).powi(2);
        let mut freq = Vec::new();
        let mut compressed = 0;
        let mut peak = 0f64;
        for _ in 0..count {
            let (area, a) = f.step(body, t, p, 1.);
            assert!(area.is_finite() && (0. ..=0.000040).contains(&area));
            assert!((0. ..=1.).contains(&a));
            peak = peak.max(area);
            if f.state.lower_m < 0. {
                assert_eq!(area, 0.);
                compressed += 1
            }
            if let Some(u) = f.state.crossing {
                assert!(u > 0. && u <= 1.);
                freq.push(f64::from(RATE) / f.state.period.unwrap());
            }
        }
        (freq, compressed, peak)
    }
    #[test]
    fn constant_pressure_starts_and_sustains_contact_without_a_clock() {
        for hz in [135., 206., 295.] {
            let mut f = Folds::new(Tissue::default());
            assert!(hold(&mut f, 0., hz, RATE / 4).0.is_empty());
            let (on, _, _) = hold(&mut f, 620., hz, RATE / 4);
            let (cycles, contacts, peak) = hold(&mut f, 620., hz, RATE / 2);
            let actual = cycles.iter().sum::<f64>() / cycles.len() as f64;
            eprintln!("mode {hz}, observed {actual}, contacts {contacts}, peak {peak}");
            assert!(on.len() > 10 && cycles.len() > 40 && contacts > 1000);
            assert!((0.75..1.2).contains(&(actual / hz)));
            assert!((actual - hz).abs() > 0.05);
            hold(&mut f, 0., hz, RATE / 5);
            assert!(f.state.velocity_m_s.abs() < 1e-5);
            assert!(f.state.lower_m.abs() < 1e-8);
            assert_eq!(hold(&mut f, 0., hz, RATE / 5).0.len(), 0);
        }
    }
    #[test]
    fn subthreshold_perturbation_dies_even_with_steady_tension() {
        let mut f = Folds::new(Tissue::default());
        f.state.lower_m = 0.0002;
        hold(&mut f, 75., 206., RATE / 2);
        assert!(f.state.velocity_m_s.abs() < 1e-8);
        assert!((f.state.lower_m - f.state.equilibrium_m).abs() < 1e-10);
        assert_eq!(f.state.period, None);
    }
    #[test]
    fn rejects_nonphysical_tissue() {
        let t = Tissue::default();
        for bad in [
            Tissue { transit_s: 0., ..t },
            Tissue {
                excursion_m: f64::NAN,
                ..t
            },
            Tissue {
                damping: f64::INFINITY,
                ..t
            },
        ] {
            assert!(bad.validate().is_err());
        }
    }
}
