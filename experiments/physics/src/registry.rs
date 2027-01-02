//! Versioned finite catalogue. Only the listed discretizations are offered.
//! A bound covers an observable within its model, never model discrepancy
//! from real matter. Costs are relative work units, not timing predictions.
use crate::{
    State,
    field::Mode,
    material::{Material, index},
    quantum::Axis,
    relativity::{beta, orbit_rate},
};

pub const VERSION: u64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Law {
    Populations,
    Cayley(u32),
    Galilean,
    Lorentz,
    Schwarzschild,
    Dilute,
    LorentzLorenz,
    Scalar(u32),
    Tensor(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Regime {
    ExactReduction,
    Approximation,
    FixedGeometry,
    Effective,
    FreeModeToy,
}

/// Observable and unit travel together. The string tag is used only at
/// the native descriptor boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observable {
    PauliMean,
    ProperLengthMetres,
    ProperRate,
    RefractiveIndex,
    FrequencySquaredNatural,
    EnergyNatural,
}

impl Observable {
    pub fn port(self) -> &'static str {
        match self {
            Self::PauliMean => "pauli_mean_1",
            Self::ProperLengthMetres => "proper_length_m",
            Self::ProperRate => "proper_rate_1",
            Self::RefractiveIndex => "index_1",
            Self::FrequencySquaredNatural => "dispersion_natural",
            Self::EnergyNatural => "energy_natural",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Populations,
    TimeSteps(u32),
    SpatialCells(u32),
    ClosedForm,
}

#[derive(Clone, Copy, Debug)]
pub struct Contract {
    pub law: Law,
    pub version: u64,
    pub regime: Regime,
    pub resolution: Resolution,
    pub input: &'static str,
    pub intermediate: &'static str,
    pub observable: Observable,
    pub boundary: &'static str,
    pub validity: &'static str,
    pub invariant: &'static str,
    pub oracle: &'static str,
    pub cost: u32,
}

use Law::*;

pub fn catalogue() -> impl Iterator<Item = Contract> {
    [
        Populations,
        Galilean,
        Lorentz,
        Schwarzschild,
        Dilute,
        LorentzLorenz,
    ]
    .into_iter()
    .chain([4, 16, 64, 256, 1024, 4096].map(Cayley))
    .chain(
        [16, 64, 256, 1024]
            .into_iter()
            .flat_map(|n| [Scalar(n), Tensor(n)]),
    )
    .map(contract)
}

pub(crate) fn contract(law: Law) -> Contract {
    use Regime::*;
    let (regime, cost) = match law {
        Populations => (ExactReduction, 1),
        Cayley(n) => (Approximation, n),
        Galilean => (Approximation, 1),
        Lorentz => (FixedGeometry, 4),
        Schwarzschild => (FixedGeometry, 6),
        Dilute => (Approximation, 1),
        LorentzLorenz => (Effective, 4),
        Scalar(n) | Tensor(n) => (FreeModeToy, n),
    };
    let (input, intermediate, observable, boundary, validity, invariant, oracle) = match law {
        Populations | Cayley(_) => (
            "bloch_rad",
            "final_bloch",
            Observable::PauliMean,
            "isolated, H along Z",
            "norm <= 1, |angle| <= 8, populations only for Z",
            "trace and mean energy",
            "analytic rotation",
        ),
        Galilean | Lorentz => (
            "separation_m",
            "clock_m",
            Observable::ProperLengthMetres,
            "inertial segment",
            "future timelike, ct 1e-6..1e6 m, |beta| <= .99",
            "interval within clock tolerance",
            "Minkowski norm",
        ),
        Schwarzschild => (
            "compactness_1",
            "orbit_rate_1",
            Observable::ProperRate,
            "vacuum, circular test orbit",
            "1e-12 <= GM/(rc²) < 1/6",
            "unit timelike tangent",
            "circular geodesic first integral",
        ),
        Dilute | LorentzLorenz => (
            "polarizability_m3_density_per_m3_nm",
            "index_interval_1",
            Observable::RefractiveIndex,
            "homogeneous, transparent, isotropic, nonmagnetic",
            "in band, 0 <= N alpha/(3 epsilon0) <= .05",
            "real positive index, vacuum limit",
            "inverse Lorentz-Lorenz",
        ),
        Scalar(_) => (
            "scalar_mode_natural",
            "omega2_natural",
            Observable::FrequencySquaredNatural,
            "periodic 2pi, free",
            "1 <= k <= 32 below Nyquist, mass 0..8",
            "positive spectrum",
            "periodic stencil and continuum",
        ),
        Tensor(_) => (
            "tt_mode_natural",
            "omega2_natural",
            Observable::EnergyNatural,
            "periodic 2pi, flat background, one free TT polarization",
            "1 <= k <= 32 below Nyquist, occupation <= 16",
            "constant occupation",
            "ladder spacing",
        ),
    };
    Contract {
        law,
        version: VERSION,
        resolution: match law {
            Populations => Resolution::Populations,
            Cayley(n) => Resolution::TimeSteps(n),
            Scalar(n) | Tensor(n) => Resolution::SpatialCells(n),
            _ => Resolution::ClosedForm,
        },
        regime,
        input,
        intermediate,
        observable,
        boundary,
        validity,
        invariant,
        oracle,
        cost,
    }
}

impl Law {
    pub(crate) fn applies(self, state: State) -> bool {
        matches!(
            (self, state),
            (Populations | Cayley(_), State::Spin(_))
                | (Galilean | Lorentz, State::Clock(_))
                | (Schwarzschild, State::Orbit { .. })
                | (Dilute | LorentzLorenz, State::Optics(_))
                | (Scalar(_), State::Field(Mode::Scalar { .. }))
                | (Tensor(_), State::Field(Mode::Tensor { .. }))
        )
    }

    /// Input interval contribution and numerical/model error stay separate.
    pub(crate) fn bounds(self, state: State) -> Option<Bounds> {
        let mut input = 0.;
        let approximation = match (self, state) {
            (Populations, State::Spin(s)) if s.valid() && s.axis == Axis::Z => 0.,
            (Cayley(n), State::Spin(s)) if s.valid() => s.error_bound(n),
            (Galilean | Lorentz, State::Clock(s)) => {
                let b = beta(s)?;
                let margin = 1e-12 * s.ct;
                if self == Galilean {
                    margin + s.ct * b * b
                } else {
                    margin
                }
            }
            (Schwarzschild, State::Orbit { compactness }) => {
                orbit_rate(compactness)?;
                1e-12
            }
            (Dilute | LorentzLorenz, State::Optics(m)) => {
                let [lo, hi] = m.loading()?;
                if self == Dilute {
                    input = 0.75 * (hi - lo);
                    // n(0)=1, n'(0)=3/2 and |n''|<4 in this range.
                    2. * hi * hi + 1e-12
                } else {
                    input = (index(hi) - index(lo)) * 0.5;
                    1e-12
                }
            }
            (Scalar(n) | Tensor(n), State::Field(mode)) => mode.error(n)?,
            _ => return None,
        };
        Some(Bounds {
            input,
            approximation,
        })
    }

    /// Keep the contrast even if adding it to unity rounds to 1.
    pub(crate) fn index_excess(self, m: Material) -> Option<f64> {
        let [lo, hi] = m.loading()?;
        let excess = |x: f64| 3. * x / ((1. - x) * (index(x) + 1.));
        match self {
            Dilute => Some(0.75 * (hi + lo)),
            LorentzLorenz => Some((excess(lo) + excess(hi)) * 0.5),
            _ => None,
        }
    }

    /// Execute only the selected pure transform and its typed readout.
    pub(crate) fn predict(self, state: State) -> Option<f64> {
        Some(match (self, state) {
            (Populations, State::Spin(s)) => s.dephase()?.mean(),
            (Cayley(n), State::Spin(s)) => s.evolve(n)?.mean(),
            (Galilean, State::Clock(s)) => s.ct,
            (Lorentz, State::Clock(s)) => s.boost(beta(s)?)?.ct,
            (Schwarzschild, State::Orbit { compactness }) => orbit_rate(compactness)?,
            (Dilute | LorentzLorenz, State::Optics(m)) => 1. + self.index_excess(m)?,
            (Scalar(n), State::Field(m)) => m.frequency_squared(n),
            (Tensor(n), State::Field(m @ Mode::Tensor { occupation, .. })) => {
                (occupation as f64 + 0.5) * m.frequency_squared(n).sqrt()
            }
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub input: f64,
    pub approximation: f64,
}

impl Bounds {
    pub fn total(self) -> f64 {
        self.input + self.approximation
    }
}
