//! One free Fourier mode in a periodic box of side 2π. Natural units.
//! A single TT polarization has zero mass. No dynamical background.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Scalar { k: u8, mass: f64 },
    Tensor { k: u8, occupation: u8 },
}

impl Mode {
    fn parameters(self) -> (f64, f64) {
        match self {
            Self::Scalar { k, mass } => (k.into(), mass),
            Self::Tensor { k, .. } => (k.into(), 0.),
        }
    }

    /// Bound with respect to the continuum, not just the discrete residual.
    pub(crate) fn error(self, cells: u32) -> Option<f64> {
        let (k, m) = self.parameters();
        if !(1.0..=32.).contains(&k) || !(0.0..=8.).contains(&m) || 2. * k >= cells as f64 {
            return None;
        }
        let h = std::f64::consts::TAU / cells as f64;
        // |x-sin x| <= x³/6, x=k h/2. For the tensor the
        // observable is E_n, not omega².
        Some(
            match self {
                Self::Scalar { .. } => k.powi(4) * h * h / 12.,
                Self::Tensor { occupation, .. } if occupation <= 16 => {
                    (occupation as f64 + 0.5) * k.powi(3) * h * h / 24.
                }
                _ => return None,
            } + 1e-10,
        )
    }

    pub(crate) fn frequency_squared(self, cells: u32) -> f64 {
        let h = std::f64::consts::TAU / cells as f64;
        let (k, m) = self.parameters();
        m * m + (2. * (k * h / 2.).sin() / h).powi(2)
    }
}
