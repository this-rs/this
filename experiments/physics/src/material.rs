//! An externally supplied molecular response, no chemistry or field solver.
//! Conservative rectangular intervals. The host warrants homogeneity,
//! dilution, negligible losses, isotropy and mu_r = 1 over the given band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub source: u64,
    pub revision: u64,
    pub density_per_m3: [f64; 2],
    /// Electric polarizability divided by vacuum permittivity, NOT alpha/(4 pi epsilon0).
    pub alpha_over_epsilon0_m3: [f64; 2],
    pub band_nm: [f64; 2],
    pub wavelength_nm: f64,
    pub transparent_isotropic: bool,
}

impl Material {
    /// Interval for N alpha / (3 epsilon0), restricted to the dilute fixture.
    pub(crate) fn loading(self) -> Option<[f64; 2]> {
        let [a, b] = self.alpha_over_epsilon0_m3;
        let [p, q] = self.density_per_m3;
        let [lo, hi] = self.band_nm;
        if !(self.source > 0
            && self.revision > 0
            && self.transparent_isotropic
            && 0.0 <= a
            && a <= b
            && b <= 1e-24
            && 0.0 <= p
            && p <= q
            && q <= 1e30
            && 100.0 <= lo
            && lo <= self.wavelength_nm
            && self.wavelength_nm <= hi
            && hi <= 1e4)
        {
            return None;
        }
        let upper = b * q / 3.;
        (upper <= 0.05).then_some([a * p / 3., upper])
    }
}

/// Monotone Lorentz–Lorenz map on [0,0.05].
pub(crate) fn index(x: f64) -> f64 {
    ((1. + 2. * x) / (1. - x)).sqrt()
}
