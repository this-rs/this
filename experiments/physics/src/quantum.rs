//! One isolated two-level system. ρ = (I + r·σ)/2 and H = ℏω σz/2.
//! The observable is a Pauli matrix with eigenvalues ±1, in units of ℏ/2
//! for spin. No draws, detector model or measured data enter these predictions.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spin {
    pub bloch: [f64; 3],
    /// Signed ωΔt in radians. Kept for subsequent intervals.
    pub angle: f64,
    /// Readout axis. The Hamiltonian always generates rotations about Z.
    pub axis: Axis,
}

impl Spin {
    /// Eight machine epsilons on |r|² allow rounding on pure states.
    pub fn valid(self) -> bool {
        let [x, y, z] = self.bloch;
        self.angle.abs() <= 8.0
            && self.bloch.iter().all(|v| v.abs() <= 1.0)
            && x * x + y * y + z * z <= 1.0 + 8.0 * f64::EPSILON
    }

    /// Implicit midpoint on the Bloch equation. Each Cayley step rotates
    /// by 2 atan(u), preserving the transverse radius in exact arithmetic.
    pub fn evolve(self, steps: u32) -> Option<Self> {
        if !self.valid() || !(1..=4096).contains(&steps) {
            return None;
        }
        let u = self.angle / (2.0 * f64::from(steps));
        let c = (1.0 - u * u) / (1.0 + u * u);
        let s = 2.0 * u / (1.0 + u * u);
        let [mut x, mut y, z] = self.bloch;
        let radius_sq = x * x + y * y;
        for _ in 0..steps {
            (x, y) = (c * x - s * y, s * x + c * y);
        }
        let mut next = Self {
            bloch: [x, y, z],
            ..self
        };
        // Never repair a larger drift as if it were rounding.
        let next_sq = x * x + y * y;
        if (next_sq - radius_sq).abs() > 1e-11 {
            return None;
        }
        // Roundoff at the sphere boundary can make the next input unphysical.
        // Restore only the transverse radius, keeping the energy unchanged.
        if !next.valid() && radius_sq > 0.0 {
            let scale = (radius_sq / next_sq).sqrt() * (1.0 - 8.0 * f64::EPSILON);
            next.bloch = [scale * x, scale * y, z];
        }
        next.valid().then_some(next)
    }

    /// Absolute error on any Pauli mean. Integrating t²/(1+t²) from
    /// 0 to |u| bounds |u - atan(u)| by |u|³/3. The last term is a
    /// numerical allowance for this bounded run, not a measurement error.
    pub fn error_bound(self, steps: u32) -> f64 {
        if !self.valid() || !(1..=4096).contains(&steps) {
            return f64::INFINITY;
        }
        self.angle.abs().powi(3) / (12.0 * f64::from(steps).powi(2)) + 1e-10
    }

    /// Expectation on the current state, before any further evolution.
    pub fn mean(self) -> f64 {
        if self.valid() {
            self.bloch[self.axis as usize]
        } else {
            f64::NAN
        }
    }

    pub fn variance(self) -> f64 {
        1.0 - self.mean().powi(2)
    }

    pub fn probability_plus(self) -> f64 {
        (1.0 + self.mean()) * 0.5
    }

    /// Conditional Lüders state. A zero-probability outcome has no such state.
    pub fn condition(self, plus: bool) -> Option<Self> {
        let sign = if plus { 1.0 } else { -1.0 };
        if !self.valid() || sign * self.mean() == -1.0 {
            return None;
        }
        let mut bloch = [0.0; 3];
        bloch[self.axis as usize] = sign;
        Some(Self { bloch, ..self })
    }

    /// Ideal projection with its result unread. Only diagonal statistics in
    /// the chosen basis survive. Energy is preserved for the Z basis.
    pub fn dephase(self) -> Option<Self> {
        let mut bloch = [0.0; 3];
        bloch[self.axis as usize] = self.mean();
        self.valid().then_some(Self { bloch, ..self })
    }
}
