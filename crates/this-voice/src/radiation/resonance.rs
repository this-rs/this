//! Reduced vocal tract driven from the same People frame as the flow pulse.
//! Piecewise plane waves. These are effective areas, not a reconstruction of
//! anatomical measurements. No resonances are rounded to the closest harmonic.
use super::{Geometry, TAU};
use num_complex::Complex64 as C;

const SOUND_SPEED: f64 = 346.;
const SECTION_M: f64 = SOUND_SPEED / (2. * 8820.);
const AREAS: usize = 8;
const FORK: usize = 3;

/// Boundary pressure divided by rho*c and volume velocity, with a common
/// area unit (cm²) throughout. The arbitrary scale cancels in output/input.
#[derive(Clone, Copy)]
struct Wave {
    p: C,
    u: C,
}
#[derive(Clone, Copy)]
struct Line {
    c: C,
    s: C,
}
impl Line {
    fn new(phase: f64, loss: f64) -> Self {
        let (sin, cos) = phase.sin_cos();
        let (a, b) = (loss.cosh(), loss.sinh());
        Self {
            c: C::new(a * cos, b * sin),
            s: C::new(b * cos, a * sin),
        }
    }
    /// Upstream transfer of a lossy cylindrical section. Both state
    /// variables are continuous at a change of cross section.
    fn upstream(self, w: Wave, area: f64) -> Wave {
        Wave {
            p: self.c * w.p + self.s * w.u / area,
            u: self.c * w.u + self.s * w.p * area,
        }
    }
    fn through(self, mut w: Wave, areas: &[f64]) -> Wave {
        for &a in areas.iter().rev() {
            w = self.upstream(w, a);
        }
        w
    }
}

// Infer a *prior* for internal sections invisible to the rig. The four
// damped pole pairs describe one round trip per section. Step down the
// denominator to get internal area discontinuities. The last reflection
// belongs to the termination, replaced below by the observed mouth.
fn prior(poles: [f64; 3]) -> [f64; AREAS] {
    let mut a = [0.; AREAS + 1];
    a[0] = 1.;
    let r = 0.96;
    for (j, hz) in poles.into_iter().chain([3860.]).enumerate() {
        let angle = TAU * hz * 2. * SECTION_M / SOUND_SPEED;
        let b = -2. * r * angle.cos();
        for i in (0..=2 * j).rev() {
            a[i + 2] += r * r * a[i];
            a[i + 1] += b * a[i];
        }
    }
    let mut k = [0.; AREAS];
    for n in (1..=AREAS).rev() {
        let v = a[n].clamp(-0.999, 0.999);
        k[n - 1] = v;
        let old = a;
        for i in 1..n {
            a[i] = (old[i] - v * old[n - i]) / (1. - v * v);
        }
    }
    let mut area = [1.; AREAS];
    for i in 1..AREAS {
        let v = k[i - 1];
        area[i] = area[i - 1] * (1. + v) / (1. - v);
    }
    let scale = 2.7 * AREAS as f64 / area.iter().sum::<f64>();
    area.map(|x| (x * scale).clamp(0.25, 8.))
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Tract {
    area: [f64; AREAS],
    lip: f64,
    port: f64,
    scale: f64,
}
impl Tract {
    /// Unperturbed internal area estimate for the same articulatory
    /// anchors and speaker. No measured movements and no nasal shunt.
    pub(super) fn nominal(poles: [f64; 3], scale: f64) -> Self {
        let area = prior(poles);
        Self {
            area,
            lip: area[7],
            port: 0.,
            scale,
        }
    }

    pub(super) fn new(g: Geometry, poles: [f64; 3], velum: f64, length: f64) -> Self {
        let mut area = prior(poles);
        let unit = |x: f32| f64::from(x.clamp(0., 1.));
        let jaw = unit(g.jaw);
        let blade = unit(g.blade);
        let back = unit(g.back);
        let tip = unit(g.tip);
        let rounding = unit(g.rounding);
        // Posterior constriction, jaw opening and independent blade/tip
        // contact. Rig weights are dimensionless. Only lip axes are in m.
        area[2] *= 1. - 0.38 * back;
        area[3] *= 1. - 0.48 * back;
        area[4] *= (0.89 + 0.9 * jaw) * (1. - 0.24 * blade);
        area[5] *= (0.86 + 1.1 * jaw) * (1. - 0.48 * blade);
        area[6] *= (0.9 + 0.8 * jaw) * (1. - 0.85 * tip);
        let lip = (TAU / 8. * 1e4 * f64::from(g.gap_m.max(0.)) * f64::from(g.width_m)).min(10.);
        area[7] = (area[7] * lip.max(0.10)).sqrt();
        Self {
            area,
            lip,
            port: 1.35 * velum.clamp(0., 1.).powi(2),
            scale: length * (1. + 0.045 * rounding),
        }
    }

    /// Complex oral and nasal outlet flows for unit glottal flow. With
    /// the port open, impose equal junction pressure and sum both incident
    /// flows before propagating back through the common pharynx.
    fn transfer(self, hz: f64) -> (C, C) {
        let f = hz * self.scale;
        let phase = TAU * f * SECTION_M / SOUND_SPEED;
        let loss = 0.013 + 0.013 * (f / 1000.).sqrt();
        let line = Line::new(phase, loss);
        // Resistive fraction of characteristic impedance. The end
        // correction is folded into the effective length. For a sealed
        // mouth u=0, leaving the oral cavity as a blind side branch.
        let load = 0.09 + 0.12 * (f / 4000.).min(1.).powi(2);
        let mouth = line.through(
            Wave {
                p: C::from(load),
                u: C::from(self.lip),
            },
            &self.area[FORK..],
        );
        let common = &self.area[..FORK];
        if self.port == 0. {
            return (self.lip / line.through(mouth, common).u, C::default());
        }
        let nose = Line::new(phase, 1.8 * loss);
        let nostrils = 1.6;
        let nasal = nose.through(
            Wave {
                p: C::from(0.18),
                u: C::from(nostrils),
            },
            &[self.port, 2.1, 3.8, 4.2, 2.9, nostrils],
        );
        // Scale the two states to a common pressure without dividing by
        // either branch pressure near an antiresonance.
        let fork = Wave {
            p: mouth.p * nasal.p,
            u: mouth.u * nasal.p + nasal.u * mouth.p,
        };
        let incoming = line.through(fork, common).u;
        (nasal.p * self.lip / incoming, mouth.p * nostrils / incoming)
    }

    pub(super) fn db(self, hz: f64) -> f64 {
        let (oral, nasal) = self.transfer(hz);
        // Coherent equal-distance far-field approximation. The radiation
        // derivative is already present in the source spectral envelope.
        10. * (oral + nasal).norm_sqr().max(1e-12).log10()
    }
    pub(super) fn opening(self) -> f64 {
        // Smooth efficiency outside the per-pulse energy normalization.
        super::ease((self.lip + self.port) / 0.55)
    }
}

/// Two mobile low modes. Lip impedance and jaw depression change
/// independently, so a rounded release need not follow a linear crossfade.
#[derive(Clone, Copy)]
pub(super) struct Release {
    low: f64,
    high: f64,
    strength: f64,
    opening: f64,
}
impl Release {
    pub(super) fn new(g: Geometry, progress: f64, strength: f64) -> Self {
        // Neck frequency scales with sqrt(area / effective length).
        let unit = |v: f32| f64::from(v.clamp(0., 1.));
        let area = TAU / 8. * f64::from(g.gap_m.max(0.)) * f64::from(g.width_m);
        let neck = (area / (0.00042 * (1. + 0.45 * unit(g.rounding))))
            .clamp(0., 1.)
            .sqrt();
        let lower = (unit(g.jaw) / 0.42).min(1.);
        let opening = 0.51 * progress + 0.27 * lower + 0.22 * neck;
        let front = 0.6 * progress + 0.4 * neck * (1. - unit(g.back));
        let [w1, w2, _] = crate::tract::target("w").unwrap().poles.map(f64::from);
        let [a1, a2, _] = crate::tract::target("a").unwrap().poles.map(f64::from);
        Self {
            low: super::mix(w1, a1, opening),
            high: super::mix(w2, a2, front),
            strength,
            opening,
        }
    }
    pub(super) fn db(self, hz: f64) -> f64 {
        let mode = |f: f64, bw: f64| {
            let r = hz / f;
            (1. - r * r).powi(2) + (r * bw / f).powi(2)
        };
        let product = mode(self.low, 160. + 30. * self.opening) * mode(self.high, 285.);
        let gain = -10. * product.log10();
        self.strength * (gain - 3.).clamp(-17., 14.) * (1. - super::ease((hz - 3000.) / 1200.))
    }
}

/// First two partials of one *measured* volume-flow cycle. A constant
/// leak must not bias the ratio. Rapidly changing and weak flow is
/// regularized at the same scale on both harmonics.
pub(super) fn flow_tilt(samples: &[(Geometry, super::Sample)], n: usize, duration: f64) -> f64 {
    let size = duration.round() as usize;
    let Some(start) = n.checked_sub((0.65 * duration).round() as usize) else {
        return 0.;
    };
    let Some(x) = samples.get(start..start + size) else {
        return 0.;
    };
    let mean = x.iter().map(|(_, s)| f64::from(s.flow_m3_s)).sum::<f64>() / size as f64;
    let mut h1 = C::default();
    let mut h2 = C::default();
    let mut z = C::from(1.);
    let step = C::from_polar(1., TAU / duration);
    for (_, s) in x {
        let v = f64::from(s.flow_m3_s) - mean;
        h1 += z * v;
        h2 += z * z * v;
        z *= step;
    }
    let floor = (size as f64 * 1e-5).powi(2);
    (10. * ((h1.norm_sqr() + floor) / (h2.norm_sqr() + floor)).log10()).clamp(-6., 9.)
}

#[cfg(test)]
mod tests {
    use super::super::Sample;
    use super::*;

    const OPEN: Geometry = Geometry {
        gap_m: 0.007,
        width_m: 0.044,
        jaw: 0.17,
        rounding: 0.,
        tip: 0.,
        blade: 0.,
        back: 0.,
    };
    const VOWEL: [f64; 3] = [595., 2010., 2920.];

    #[test]
    fn passive_propagation_and_pressure_continuity() {
        let end = Wave {
            p: C::new(0.7, 0.2),
            u: C::new(1.5, -0.5),
        };
        let power = |w: Wave| (w.p * w.u.conj()).re;
        for hz in [100., 750., 2140., 3890.] {
            for loss in [0., 0.015, 0.05] {
                let line = Line::new(TAU * hz * SECTION_M / SOUND_SPEED, loss);
                assert!((line.c * line.c - line.s * line.s - C::from(1.)).norm() < 1e-12);
                let mut w = end;
                for a in prior(VOWEL) {
                    let next = line.upstream(w, a);
                    if loss == 0. {
                        assert!((power(next) - power(w)).abs() < 1e-10);
                    } else {
                        assert!(power(next) > power(w));
                    }
                    w = next;
                }
            }
        }
    }
    #[test]
    fn uniform_tube_has_odd_quarter_waves_and_inverse_length_scaling() {
        let tube = Tract {
            area: [2.; 8],
            lip: 2.,
            port: 0.,
            scale: 1.,
        };
        let long = Tract {
            scale: 1.15,
            ..tube
        };
        let quarter = SOUND_SPEED / (4. * SECTION_M * 8.);
        for k in [1., 3., 5., 7.] {
            let f = k * quarter;
            let peak = tube.db(f);
            assert!(peak > tube.db(f - quarter * 0.5) + 3.);
            assert!(peak > tube.db(f + quarter * 0.5) + 3.);
            assert!((peak - long.db(f / 1.15)).abs() < 1e-10);
        }
    }
    #[test]
    fn anchors_survive_the_inverse_area_estimate() {
        for poles in [
            VOWEL,
            [820., 1450., 2930.],
            [405., 2270., 3020.],
            [430., 890., 2590.],
        ] {
            let t = Tract::nominal(poles, 1.);
            assert!(t.area.into_iter().all(|a| (0.25..=8.).contains(&a)));
            for f in poles {
                let left = t.db(f - 180.);
                let right = t.db(f + 180.);
                assert!(
                    t.db(f) > left.max(right),
                    "{poles:?} {f} {left} {} {right}",
                    t.db(f)
                );
            }
        }
    }
    #[test]
    fn closed_mouth_conserves_nasal_path_and_sealed_port_decouples() {
        let shut = Geometry {
            gap_m: -0.001,
            ..OPEN
        };
        let sealed = Tract::new(shut, VOWEL, 0., 1.);
        let nasal = Tract::new(shut, VOWEL, 1., 1.);
        let oral = Tract::new(OPEN, VOWEL, 0., 1.);
        let mixed = Tract::new(OPEN, VOWEL, 0.6, 1.);
        let slight = Tract::new(OPEN, VOWEL, 1e-6, 1.);
        assert_eq!(sealed.opening(), 0.);
        assert_eq!(nasal.opening(), 1.);
        let mut cancellation = 0f64;
        for n in 1..=440 {
            let f = 10. * n as f64;
            assert_eq!(sealed.transfer(f), (C::default(), C::default()));
            assert_eq!(nasal.transfer(f).0, C::default());
            assert!(nasal.transfer(f).1.norm() > 0.);
            assert_eq!(oral.transfer(f).1, C::default());
            assert!((slight.db(f) - oral.db(f)).abs() < 1e-6);
            let (a, b) = mixed.transfer(f);
            cancellation = cancellation.max(1. - (a + b).norm() / (a.norm() + b.norm()));
            assert!(mixed.db(f).is_finite());
        }
        assert!(cancellation > 0.25);
    }
    #[test]
    fn geometry_controls_distinct_resonances() {
        let base = Tract::new(OPEN, VOWEL, 0., 1.);
        let response = |g| {
            let t = Tract::new(g, VOWEL, 0., 1.);
            [570., 1350., 2070., 3120.].map(|f| t.db(f) - base.db(f))
        };
        let jaw = response(Geometry { jaw: 0.8, ..OPEN });
        let blade = response(Geometry { blade: 0.8, ..OPEN });
        let back = response(Geometry { back: 0.8, ..OPEN });
        let tip = response(Geometry { tip: 0.8, ..OPEN });
        let rounded = response(Geometry {
            rounding: 0.8,
            ..OPEN
        });
        for v in [jaw, blade, back, tip, rounded] {
            assert!(v.iter().any(|d| d.abs() > 1.));
        }
        // A single gain or one shared frequency warp could not account
        // for independent first and second formant motion.
        let peak = |g, lo, hi| {
            let t = Tract::new(g, VOWEL, 0., 1.);
            (lo..hi)
                .max_by(|&a, &b| t.db(a as f64).total_cmp(&t.db(b as f64)))
                .unwrap() as f64
        };
        let shifts = |g| {
            [
                peak(g, 350, 930) - peak(OPEN, 350, 930),
                peak(g, 1600, 2400) - peak(OPEN, 1600, 2400),
            ]
        };
        let [a, b] = shifts(Geometry { jaw: 0.8, ..OPEN });
        let [c, d] = shifts(Geometry { blade: 0.8, ..OPEN });
        assert!((a * d - b * c).abs() > 100.);
    }
    #[test]
    fn glottal_ratio_ignores_constant_leak_and_short_edges() {
        let source = |h: f64, leak: f64| {
            (0..500)
                .map(|k| {
                    let x = TAU * k as f64 / 200.;
                    let flow = leak + 0.0002 * (x.sin() + h * (2. * x).sin());
                    (
                        OPEN,
                        Sample {
                            pcm: 0.,
                            pressure_pa: 700.,
                            flow_m3_s: flow as f32,
                            f0_hz: 220.5,
                            velum: 0.,
                            aperture_m2: 0.0002,
                        },
                    )
                })
                .collect::<Vec<_>>()
        };
        let half = source(0.5, 0.00035);
        assert_eq!(flow_tilt(&half, 5, 200.), 0.);
        assert_eq!(flow_tilt(&half, 499, 200.), 0.);
        let x = flow_tilt(&half, 244, 200.);
        assert!((x - 20. * 2f64.log10()).abs() < 0.2);
        assert!((x - flow_tilt(&source(0.5, 0.00055), 244, 200.)).abs() < 1e-5);
        assert!(flow_tilt(&source(1., 0.00055), 244, 200.).abs() < 1e-5);
    }
}

#[test]
fn mobile_modes_move_without_adding_a_high_frequency_peak() {
    let closed = Geometry {
        gap_m: 0.003,
        width_m: 0.032,
        jaw: 0.09,
        back: 0.55,
        rounding: 0.8,
        blade: 0.,
        tip: 0.,
    };
    let open = Geometry {
        gap_m: 0.013,
        width_m: 0.04,
        jaw: 0.4,
        back: 0.,
        rounding: 0.,
        ..closed
    };
    let first = Release::new(closed, 0., 1.);
    let middle = Release::new(open, 0., 1.);
    let last = Release::new(open, 1., 1.);
    assert!(first.low < middle.low && middle.low < last.low);
    assert!(first.high < middle.high && middle.high < last.high);
    assert!(first.db(450.) > first.db(900.));
    assert!(last.db(450.) < last.db(900.));
    for f in (0..22051).step_by(25) {
        let v = last.db(f as f64);
        assert!((-17. ..=14.).contains(&v));
        if f >= 4200 {
            assert_eq!(v, 0.);
        }
    }
}
