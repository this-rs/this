//! Modulation of a uniformly sampled scalar trajectory, e.g. log amplitude
//! or a spectral contrast. Do not concatenate voiced fragments across gaps.
use std::f64::consts::TAU;

#[derive(Clone, Debug)]
pub struct Modulation {
    /// Frequency spacing of the zero-padded transform in Hz.
    pub bin_hz: f64,
    /// One-sided energy per bin. The sum equals the Hann-squared weighted
    /// mean square about the Hann-weighted mean, in squared input units.
    pub energy: Vec<f64>,
}

/// Remove the weighted DC component and apply a periodic Hann window.
/// Fractional-bin tones spread across bins. Padding does not improve the
/// physical resolution (which depends on the observation duration).
pub fn measure(x: &[f64], hop_seconds: f64) -> Result<Modulation, &'static str> {
    if !(4..=1_048_576).contains(&x.len())
        || x.iter().any(|a| !a.is_finite())
        || !hop_seconds.is_finite()
        || hop_seconds <= 0.
    {
        return Err("invalid modulation trajectory");
    }
    let n = x.len().next_power_of_two();
    let bin_hz = hop_seconds.recip() / n as f64;
    if !(bin_hz.is_finite() && bin_hz > 0.) {
        return Err("invalid modulation rate");
    }
    let mut r = vec![0.; n];
    let mut i = vec![0.; n];
    let mut mean = 0.;
    let mut power = 0.;
    let mut mass = 0.;
    for (j, &v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (TAU * j as f64 / x.len() as f64).cos();
        mean += w * v;
        power += w * w;
        mass += w;
        r[j] = w;
    }
    for (w, &v) in r.iter_mut().zip(x) {
        *w *= v - mean / mass;
    }
    super::forward_fft(&mut r, &mut i)?;
    let mut energy = Vec::with_capacity(n / 2 + 1);
    for j in 0..=n / 2 {
        let factor = if j == 0 || j == n / 2 { 1. } else { 2. };
        let e = factor * (r[j] * r[j] + i[j] * i[j]) / (power * n as f64);
        if !e.is_finite() {
            return Err("nonfinite modulation energy");
        }
        energy.push(e);
    }
    Ok(Modulation { bin_hz, energy })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_offset_nyquist_and_resolution() {
        let x: Vec<_> = (0..128)
            .map(|j| 11. + 2. * (TAU * j as f64 / 8.).sin())
            .collect();
        let m = measure(&x, 1. / 64.).unwrap();
        assert_eq!(m.bin_hz, 0.5);
        assert!(m.energy[16] > m.energy[15] && m.energy[16] > m.energy[17]);
        assert!((m.energy.iter().sum::<f64>() - 2.).abs() < 1e-12);
        let y: Vec<_> = (0..128)
            .map(|j| if j % 2 == 0 { 1. } else { -1. })
            .collect();
        assert!((measure(&y, 0.02).unwrap().energy.iter().sum::<f64>() - 1.).abs() < 1e-12);
    }
    #[test]
    fn padding_obeys_parseval_and_rejects_bad_inputs() {
        let x: Vec<_> = (0..113).map(|j| (j as f64 * 1.35).cos()).collect();
        let w: Vec<_> = (0..113)
            .map(|j| (TAU * j as f64 / 226.).sin().powi(2))
            .collect();
        let mean = x.iter().zip(&w).map(|(a, b)| a * b).sum::<f64>() / w.iter().sum::<f64>();
        let expected = x
            .iter()
            .zip(&w)
            .map(|(a, b)| ((a - mean) * b).powi(2))
            .sum::<f64>()
            / w.iter().map(|b| b * b).sum::<f64>();
        let actual = measure(&x, 0.02).unwrap().energy.iter().sum::<f64>();
        assert!((actual - expected).abs() < 1e-12);
        assert!(measure(&[f64::NAN; 8], 0.1).is_err());
        assert!(measure(&x, 0.).is_err());
        assert!(measure(&[0.; 3], 0.1).is_err());
        assert!(
            measure(&[42.; 75], 0.02)
                .unwrap()
                .energy
                .iter()
                .sum::<f64>()
                < 1e-21
        );
    }
}
