//! Reduced tracheal load. A wave returns to the glottis after travelling
//! twice the airway length. Only the fluctuating flow drives this branch.
//! The mean pressure already belongs to the expiratory model.
use crate::RATE;
const SPEED: f64 = 346.;
// Effective area 2.4 cm². A parallel compliant wall takes part of the
// fluctuating volume velocity. These are exploratory population values.
const IMPEDANCE: f64 = 0.32 * 1.2 * SPEED / 2.4e-4;
const REFLECTION: f64 = -0.46;
pub(crate) struct Trachea {
    buffer: Vec<f64>,
    head: usize,
    fraction: f64,
    mean: f64,
    incoming: f64,
}

impl Trachea {
    pub fn new(length_m: f64) -> Self {
        let delay = 2. * length_m * f64::from(RATE) / SPEED;
        Self {
            buffer: vec![0.; delay.floor() as usize + 1],
            head: 0,
            fraction: delay.fract(),
            mean: 0.,
            incoming: 0.,
        }
    }

    fn incident(&self) -> f64 {
        // head holds the oldest sample, one older than floor(delay).
        let next = (self.head + 1) % self.buffer.len();
        REFLECTION
            * (self.fraction * self.buffer[self.head] + (1. - self.fraction) * self.buffer[next])
    }

    /// Simultaneous solution of Bernoulli and the pressure boundary.
    /// Q = k sqrt(dp), dp = static + 2 incident - Z(Q - mean).
    /// Use the conjugate root at very small pressure to avoid cancellation.
    pub fn step(&mut self, static_pa: f64, area_m2: f64, limit: f64) -> (f64, f64) {
        self.step_with_port(static_pa, area_m2, limit, (0., 0.))
    }

    /// The oral branch is in series with the glottis. Only tracheal
    /// flow waves enter the return buffer; the oral state is separate.
    pub fn step_with_port(
        &mut self,
        static_pa: f64,
        area_m2: f64,
        limit: f64,
        (offset, z): (f64, f64),
    ) -> (f64, f64) {
        self.incoming = self.incident();
        let head = static_pa + 2. * self.incoming + IMPEDANCE * self.mean - offset;
        let k = area_m2 * (2_f64 / 1.2).sqrt();
        let half = 0.5 * (IMPEDANCE + z) * k;
        let flow = if head > 0. {
            (k * head / ((half * half + head).sqrt() + half)).min(limit)
        } else {
            0.
        };
        let load = IMPEDANCE * (flow - self.mean);
        let dp = (head - (IMPEDANCE + z) * flow).max(0.);
        self.buffer[self.head] = self.incoming - load;
        self.head = (self.head + 1) % self.buffer.len();
        self.mean += (flow - self.mean) * (1. - (-1. / (0.012 * f64::from(RATE))).exp());
        (dp, flow)
    }
}
