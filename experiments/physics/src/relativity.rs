//! Inertial 1+1 coordinates (ct,x) in metres, signature (+,-).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Separation {
    pub ct: f64,
    pub x: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Causal {
    Coincident,
    Timelike,
    Lightlike,
    Spacelike,
}

impl Separation {
    /// Exact classification of the supplied coordinates, without instrument error.
    pub fn causal(self) -> Option<Causal> {
        use std::cmp::Ordering::*;
        if !self.valid() {
            return None;
        }
        Some(match self.ct.abs().partial_cmp(&self.x.abs())? {
            Equal if self.ct == 0. => Causal::Coincident,
            Equal => Causal::Lightlike,
            Greater => Causal::Timelike,
            Less => Causal::Spacelike,
        })
    }

    fn valid(self) -> bool {
        self.ct.abs() <= 1e12 && self.x.abs() <= 1e12
    }

    /// Only return coordinates reusable in the same domain (±10¹² m).
    /// Near the light cone, rounding can erase a strict causal distinction.
    pub fn boost(self, beta: f64) -> Option<Self> {
        let causal = self.causal()?;
        if !(0.0..=0.99).contains(&beta.abs()) {
            return None;
        }
        let gamma = 1.0 / ((1.0 - beta) * (1.0 + beta)).sqrt();
        let out = Self {
            ct: gamma * (self.ct - beta * self.x),
            x: gamma * (self.x - beta * self.ct),
        };
        (out.causal()? == causal).then_some(out)
    }
}

/// Future timelike segment. The classical clock error is at most beta² ct.
pub(crate) fn beta(s: Separation) -> Option<f64> {
    if s.causal()? != Causal::Timelike || !(1e-6..=1e6).contains(&s.ct) {
        return None;
    }
    let b = s.x / s.ct;
    (b.abs() <= 0.99).then_some(b)
}

/// Circular Schwarzschild orbit. Geometric units, u=GM/(rc²).
/// Use g_tt and g_phi,phi (dphi/dt)^2 at the equator. Coordinate time
/// is normalized at infinity. Excludes the marginally stable orbit.
pub(crate) fn orbit_rate(u: f64) -> Option<f64> {
    if !(1e-12..1. / 6.).contains(&u) {
        return None;
    }
    let radius = u.recip(); // GM/c² = 1
    let omega = (1.0 / radius.powi(3)).sqrt();
    Some((1.0 - 2.0 * u - (radius * omega).powi(2)).sqrt())
}
