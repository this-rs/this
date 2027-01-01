//! Reversible perturbations of the fold mode. A fast elastic response and
//! slower adaptation see the same load. Their difference rejects steady
//! inputs. Nothing integrates a pitch error, advances a phase or draws noise.
//! Time constants and gains are hypotheses for this reduced model.

use super::{Body, Tissue};
use crate::RATE;
use std::f64::consts::PI;

struct Relaxation {
    fast: f64,
    slow: f64,
    a: f64,
    b: f64,
}

impl Relaxation {
    fn new(fast_s: f64, slow_s: f64) -> Self {
        let alpha = |t: f64| 1. - (-1. / (f64::from(RATE) * t)).exp();
        Self {
            fast: 0.,
            slow: 0.,
            a: alpha(fast_s),
            b: alpha(slow_s),
        }
    }

    fn step(&mut self, x: f64) -> f64 {
        self.fast += self.a * (x - self.fast);
        self.slow += self.b * (x - self.slow);
        self.fast - self.slow
    }
}

pub(super) struct Response {
    amount: f64,
    load: Relaxation,
    pull: Relaxation,
    impact: Relaxation,
    initialized: bool,
}

impl Response {
    pub(super) fn new(amount: f64) -> Self {
        Self {
            amount,
            load: Relaxation::new(0.004, 0.052),
            pull: Relaxation::new(0.018, 0.084),
            impact: Relaxation::new(0.0014, 0.028),
            initialized: false,
        }
    }

    /// The previous sample supplies both the loaded pressure and dissipated
    /// energy. The motor command is fresh every step, never a perturbed value.
    pub(super) fn advance(
        &mut self,
        body: Body,
        tissue: Tissue,
        tension: f64,
        pressure: f64,
        contact_work: f64,
        adduction: f64,
    ) -> (f64, f64) {
        if !self.initialized {
            self.pull.fast = tension;
            self.pull.slow = tension;
            self.initialized = true;
        }
        let length = body.fold_length_m;
        // Project pressure on one characteristic strip of the margin.
        // Tension opposes that force and sets the velocity scale omega*x.
        let force = pressure.max(0.) * length * tissue.excursion_m;
        let load = self.load.step(force / tension);
        let pull = self.pull.step(tension) / self.pull.slow;
        let omega = PI / length * (tension / body.linear_mass_kg_m).sqrt();
        let modal_mass = body.linear_mass_kg_m * length * 0.5;
        let energy = 0.5 * modal_mass * (omega * tissue.excursion_m).powi(2);
        // Power lost in the contact dashpot relative to modal energy per
        // radian. A short collision changes the lag on the next few cycles.
        let impact = self
            .impact
            .step(contact_work * f64::from(RATE) / (energy * omega));
        let drive = self.amount * adduction.clamp(0., 1.);
        if drive == 0. {
            return (tension, tissue.transit_s);
        }
        // Transient stretching stiffens the mode. Compression relaxes that
        // stretch and temporarily retards the superior margin. Scale travel
        // time as inverse wave speed and stay within Tissue's tested range.
        let strain = (2.4 * load + 0.11 * pull - 0.4 * impact).clamp(-0.06, 0.06);
        let stiffness = 1. + drive * strain;
        let lag = (1. + drive * impact.clamp(-0.09, 0.09)) / stiffness.sqrt();
        let transit = (tissue.transit_s * lag).clamp(0.00015, 0.00050);
        (tension * stiffness, transit)
    }
}

/// Normalized longitudinal recruitment during abduction, followed by
/// relaxation under sustained adduction. Neither a phone index nor an
/// oscillator is needed. The slow state survives brief interruptions.
pub(super) struct Recruitment {
    amount: f64,
    reserve: f64,
    engage: f64,
    release: f64,
}
impl Recruitment {
    pub(super) fn new(amount: f64) -> Self {
        let alpha = |s: f64| 1. - (-1. / (f64::from(RATE) * s)).exp();
        Self {
            amount,
            reserve: 0.,
            engage: alpha(0.035),
            release: alpha(0.063),
        }
    }
    pub(super) fn step(&mut self, adduction: f64) -> f64 {
        let open = 1. - adduction.clamp(0., 1.);
        let rate = if open > self.reserve {
            self.engage
        } else {
            self.release
        };
        self.reserve += rate * (open - self.reserve);
        // Multiply stiffness, keeping a neutral point between fully
        // relaxed phonation and a fully abducted larynx.
        (self.amount * 0.48 * (self.reserve - 0.31)).exp()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vibration::Folds;

    #[test]
    fn steady_inputs_relax_and_distinct_loads_have_distinct_effects() {
        let b = Body::default();
        let t = Tissue::default();
        let mut r = Response::new(1.);
        let pull = 0.26;
        assert_eq!(r.advance(b, t, pull, 0., 0., 1.), (pull, t.transit_s));
        let (stretched, fast) = r.advance(b, t, pull, 700., 0., 1.);
        assert!(stretched > pull && fast < t.transit_s);
        // Two seconds under a fixed load leave no persistent pitch offset.
        for _ in 0..2 * RATE {
            r.advance(b, t, pull, 700., 0., 1.);
        }
        let (relaxed, lag) = r.advance(b, t, pull, 700., 0., 1.);
        assert!((relaxed - pull).abs() < 1e-10);
        assert!((lag - t.transit_s).abs() < 1e-12);
        let (compressed, slow) = r.advance(b, t, pull, 700., 1e-8, 1.);
        assert!(compressed < pull && slow > t.transit_s);
        // Test a change of command alone at fixed transverse load ratio.
        let mut r = Response::new(1.);
        r.advance(b, t, pull, 0., 0., 1.);
        let (raised, _) = r.advance(b, t, 1.2 * pull, 0., 0., 1.);
        assert!(raised > 1.2 * pull);
    }

    #[test]
    fn bypass_and_whisper_have_the_same_trajectory_as_the_base_model() {
        let b = Body::default();
        let t = Tissue::default();
        for (amount, adduction) in [(0., 1.), (1., 0.)] {
            let mut base = Folds::new(t);
            let mut test = Folds::new(t).with_response(amount);
            for n in 0..RATE / 5 {
                let pa = if n < RATE / 10 { 610. } else { 350. };
                let original = base.step(b, 0.26, pa, adduction);
                let actual = test.step(b, 0.26, pa, adduction);
                assert_eq!(actual, original);
                assert_eq!(test.state.effective_tension_n, 0.26);
                assert_eq!(test.state.transit_s, t.transit_s);
                assert_eq!(test.state.lower_m, base.state.lower_m);
                assert_eq!(test.state.upper_m, base.state.upper_m);
                assert_eq!(test.state.period, base.state.period);
                assert_eq!(test.state.crossing, base.state.crossing);
                if adduction == 0. {
                    assert_eq!(actual.1, 0.);
                    assert_eq!(test.state.contact_work_j, 0.);
                }
            }
        }
    }

    #[test]
    fn collisions_feed_back_into_the_next_cycle_with_bounded_effort() {
        let b = Body::default();
        let t = Tissue::default();
        let mut f = Folds::new(t).with_response(1.);
        let mut work = 0.;
        let mut cycles = 0;
        let mut changed = false;
        for n in 0..RATE / 2 {
            let pa = if n < RATE / 4 { 620. } else { 480. };
            let (area, strength) = f.step(b, 0.26, pa, 1.);
            let s = f.state;
            assert!(area.is_finite() && area >= 0.);
            assert!((0. ..=1.).contains(&strength));
            assert!((0.26 * 0.94..=0.26 * 1.06).contains(&s.effective_tension_n));
            assert!((0.00015..=0.00050).contains(&s.transit_s));
            assert!(s.contact_work_j.is_finite() && s.contact_work_j >= 0.);
            work += s.contact_work_j;
            cycles += usize::from(s.crossing.is_some());
            changed |= s.effective_tension_n != 0.26 && s.transit_s != t.transit_s;
        }
        assert!(changed && work > 0. && cycles > 40);
    }

    #[test]
    fn abduction_primes_the_next_attack_without_a_pitch_clock() {
        let mut r = Recruitment::new(1.);
        let rest = r.step(1.);
        let mut peak = 0.;
        for _ in 0..RATE / 4 {
            peak = r.step(0.);
        }
        let mut prev = peak;
        for _ in 0..RATE / 2 {
            let v = r.step(1.);
            assert!(v <= prev && v >= rest && prev - v < 0.001);
            prev = v;
        }
        assert!(peak > 1.3 && (prev - rest).abs() < 0.001);
        let mut disabled = Recruitment::new(0.);
        for a in [0., 1., 0.4] {
            assert_eq!(disabled.step(a), 1.);
        }
    }
}
