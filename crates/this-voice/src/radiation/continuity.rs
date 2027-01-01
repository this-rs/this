//! Control at vocal-fold time scales. No PCM post-processing.
use super::{SR, mix};
use crate::Sample;

/// The first pole models muscle activation, the second the inertial
/// response of the folds. Work in samples per cycle so the bound is
/// independent of the register. Constants are provisional.
pub(super) struct Tension {
    activation: f64,
    period: f64,
    alpha: f64,
    beta: f64,
}

impl Tension {
    pub fn new(hz: f64) -> Self {
        Self {
            activation: SR / hz,
            period: SR / hz,
            alpha: 1. - (-1. / (0.009 * SR)).exp(),
            beta: 1. - (-1. / (0.012 * SR)).exp(),
        }
    }

    pub fn advance(&mut self, hz: f64) -> f64 {
        const SPEED: f64 = 0.024;
        self.activation = mix(self.activation, SR / hz, self.alpha);
        self.period += SPEED * ((self.activation - self.period) * self.beta / SPEED).tanh();
        SR / self.period
    }
}

/// The phase crossing lies between the previous and current frame.
pub(super) fn closure_flow(previous: Sample, current: Sample, fraction: f64) -> f64 {
    mix(
        f64::from(previous.flow_m3_s),
        f64::from(current.flow_m3_s),
        fraction,
    )
}

/// Quasi-static pressure sensitivity around a 0.55 kPa working point.
/// Bound large excursions during releases and projected speech.
pub(super) fn loaded_pitch(hz: f64, sensitivity: f64, pressure_pa: f64) -> f64 {
    let relative = ((pressure_pa - 550.) * 0.001).clamp(-0.55, 0.55);
    hz * (1. + relative * sensitivity)
}

/// First-order pressure radiation from fluctuations of volume flow.
/// Scale the turnover with the simulated glottal return (6–8% of a
/// cycle). This is a reduced model, not a measured lip impedance.
pub(super) fn aspiration_power(hz: f64, f0: f64, sonority: f64) -> f64 {
    if f0 <= 0. {
        return 1.;
    }
    let corner = f0 / (std::f64::consts::TAU * 0.07);
    mix(1., hz * hz / (hz * hz + corner * corner), sonority)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn inertial_step_is_monotone_bounded_and_converges_in_both_registers() {
        for (start, end) in [(135., 290.), (300., 95.)] {
            let mut t = Tension::new(start);
            let mut hz = start;
            for _ in 0..SR as usize {
                let next = t.advance(end);
                assert!((SR / next - SR / hz).abs() <= 0.0240001);
                assert!((end - next).abs() <= (end - hz).abs() + 1e-10);
                hz = next;
            }
            assert!((hz - end).abs() < 1e-6);
        }
        assert_eq!(loaded_pitch(200., 0., 0.), 200.);
        assert_eq!(loaded_pitch(200., 0.2, 550.), 200.);
        assert!(loaded_pitch(200., 0.2, 0.) < 200.);
        assert!(loaded_pitch(200., 0.2, 1300.) > 200.);
    }

    #[test]
    fn fractional_closure_rejects_grid_locked_amplitude_modulation() {
        // The glottal return crosses the same physical aperture at all offsets.
        for hz in [135., 206., 300.] {
            for length in [0.061, 0.077] {
                let flow = |offset: f64| {
                    let phase = 0.475 + offset * hz / SR;
                    let area = 0.535 + 0.5 * (PI * (phase - 0.44) / length).cos();
                    Sample {
                        flow_m3_s: (1.2e-5 * area * (2_f64 * 690. / 1.2).sqrt()) as f32,
                        pressure_pa: 690.,
                        f0_hz: hz as f32,
                        velum: 0.,
                        aperture_m2: 0.00015,
                        pcm: 0.,
                    }
                };
                let db = |v: f64| 20. * (0.73 + 0.27 * v / 0.00028).log10();
                let target = db(f64::from(flow(0.).flow_m3_s));
                assert!(target - db(f64::from(flow(1.).flow_m3_s)) > 0.2);
                for i in 0..=128 {
                    let f = i as f64 / 128.;
                    let got = closure_flow(flow(-f), flow(1. - f), f);
                    assert!((db(got) - target).abs() < 0.01);
                }
            }
        }
    }

    #[test]
    fn voiced_aspiration_rolls_off_without_touching_whisper_or_jets() {
        for hz in [0., 100., 400., 1800., 9500.] {
            assert_eq!(aspiration_power(hz, 0., 1.), 1.);
            assert_eq!(aspiration_power(hz, 200., 0.), 1.);
        }
        let low = aspiration_power(200., 200., 1.);
        assert!(low > 0. && low < 0.25);
        assert!(aspiration_power(4000., 200., 1.) > 0.98);
        assert!((low - aspiration_power(135., 135., 1.)).abs() < 1e-12);
    }

    #[test]
    fn approach_to_compound_glide_does_not_restart_the_vowel() {
        use super::super::{Drive, Envelope, Profile};
        use crate::{CognitivePersona, Geometry, Identity, Intent, PersonaId, Plan, Span};
        let schedule = [
            Span {
                first: 0,
                end: 2300,
                phone: "ʁ",
                stress: false,
            },
            Span {
                first: 2300,
                end: 7300,
                phone: "wa",
                stress: true,
            },
        ];
        let id = Identity {
            pitch_hz: 206.,
            tract_scale: 1.,
            seed: 31,
        };
        let persona = CognitivePersona::new(PersonaId(31), "lab", "in-memory");
        let p = Plan::from_gestures(&schedule, id, Intent::default(), &persona).unwrap();
        let geometry = Geometry {
            gap_m: 0.005,
            width_m: 0.045,
            jaw: 0.3,
            rounding: 0.,
            tip: 0.,
            blade: 0.,
            back: 0.,
        };
        let shape = Envelope {
            db: [-10.; 160],
            level: -23.,
            onset: [0.; 160],
            offset: [0.; 160],
        };
        let drive = Drive::capture_inertial(0., &p, |_| geometry, |_| Some(&shape))
            .unwrap()
            .with_connected_voicing();
        let mut last = 0.;
        let mut crossed = false;
        for n in 0..7300 {
            let (a, b, t) = drive.pair(usize::from(n >= 2300), n as f64, Profile::default());
            let vowel = mix(
                a.glide.map_or(0., |(_, u)| u),
                b.glide.map_or(0., |(_, u)| u),
                t,
            );
            crossed |= a.phone == "ʁ" && b.glide.is_some();
            assert!(vowel >= last && vowel - last < 0.002);
            last = vowel;
        }
        assert!(crossed);
        assert_eq!(last, 1.);
    }
}
