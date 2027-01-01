//! A single oral input mode reduced to two energy coordinates.
//! No static pressure here: the slow closure law already supplies it.
//! See Titze (2008), doi:10.1121/1.2832337, for the distinction between
//! feedback to flow and feedback to tissue. The model and constants below
//! are hypotheses, not a reconstruction of that paper's model.
use crate::RATE;
use std::f64::consts::TAU;

#[derive(Default)]
pub(crate) struct OralLoad {
    u: f64,
    v: f64,
    coupling: f64,
    step_angle: f64,
    denominator: f64,
}

impl OralLoad {
    /// Effective compliance and inertance in power-normalised coordinates.
    /// u' = kQ - omega*v - d*u, v' = omega*u, p = k*u.
    /// Energy E=(u²+v²)/2 in J. For arbitrary time-varying k and omega,
    /// backward Euler gives dE = h*p*Q - h*d*u² - |dx|²/2.
    /// This deliberately omits mechanical work by moving cavity walls.
    pub fn tune(&mut self, passage_m2: f64, jaw: f64, nasal: f64, amount: f64) {
        let h = 1. / f64::from(RATE);
        let neck = (passage_m2 / 0.00015).clamp(0., 1.).sqrt();
        let opening = 0.56 * neck + 0.44 * (jaw / 0.42).clamp(0., 1.);
        let omega = TAU * (260. + 510. * opening);
        self.step_angle = h * omega;
        // A nasal shunt dissipates energy. At a fixed frequency, the
        // resonance resistance is k²/d. Effective area ~3 cm².
        let damping = omega * (0.44 + 0.65 * nasal.clamp(0., 1.));
        self.coupling = (amount * omega * 1.2 * 346. / 0.0003).sqrt();
        self.denominator = 1. + h * damping + self.step_angle * self.step_angle;
    }

    /// Eliminate both unknowns before the glottal solve: p = offset + z Q.
    pub fn port(&self) -> (f64, f64) {
        let k = self.coupling / self.denominator;
        (
            k * (self.u - self.step_angle * self.v),
            k * self.coupling / f64::from(RATE),
        )
    }

    pub fn accept(&mut self, flow: f64) -> f64 {
        self.u = (self.u - self.step_angle * self.v + self.coupling * flow / f64::from(RATE))
            / self.denominator;
        self.v += self.step_angle * self.u;
        self.coupling * self.u
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_tract_cannot_produce_net_energy() {
        let mut x = OralLoad::default();
        let mut work = 0.;
        let mut peak = 0f64;
        for i in 0..44100 {
            let t = i as f64 / f64::from(RATE);
            let q = if i < 32000 {
                0.00014 * (1. + (TAU * 234. * t).sin())
            } else {
                0.
            };
            x.tune(
                0.0001 * (1. + (TAU * 23. * t).sin()),
                (TAU * 4. * t).cos(),
                t,
                0.27,
            );
            let (a, z) = x.port();
            let p = x.accept(q);
            assert!((a + z * q - p).abs() < 1e-10 && z >= 0.);
            work += p * q / f64::from(RATE);
            assert!(work + 1e-15 >= 0.5 * (x.u * x.u + x.v * x.v));
            peak = peak.max(p.abs());
        }
        assert!(peak > 1. && x.u.abs() + x.v.abs() < 1e-12 && work > 0.);
    }
    #[test]
    fn steady_flow_and_reactance_change() {
        for hz in [200., 1150.] {
            let mut x = OralLoad::default();
            x.tune(0.00015, 0.42, 0., 0.36);
            let mut quad = 0.;
            for n in 0..44100 {
                let t = TAU * hz * n as f64 / f64::from(RATE);
                let p = x.accept(0.0001 * (1. + t.sin()));
                if n > 22049 {
                    quad += p * t.cos();
                }
            }
            assert!(if hz < 770. { quad > 0. } else { quad < 0. });
            for _ in 0..44100 {
                x.accept(0.0001);
            }
            assert!(x.accept(0.0001).abs() < 1e-8);
        }
    }
}
