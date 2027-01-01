//! Relative-pressure paths from a moving mouth to two fixed ear landmarks.
//! World coordinates in metres, all instants on the mouth's sample clock.
//! First-order image sources in a rectangular room. No late field, pinna
//! impulse response or calibrated eardrum pressure is implied.
use crate::{Error, RATE};
use glam::DVec3;
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug)]
pub struct Scene {
    pub size_m: [f64; 3],
    /// Pressure reflection coefficient of each plane: x0,x1,y0,y1,z0,z1.
    /// All zeros gives the direct sound only.
    pub walls: [f64; 6],
    pub air_celsius: f64,
    /// Left, right. These coordinates already include listener orientation.
    pub ears_m: [[f64; 3]; 2],
}
#[derive(Clone, Copy, Debug)]
pub struct Emission {
    /// Index in the mouth PCM, beginning at zero.
    pub sample: u32,
    pub mouth_m: [f64; 3],
    pub forward: [f64; 3],
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Ray {
    pub distance_m: f64,
    pub delay_samples: f64,
    /// DC gain relative to free field on axis at one metre.
    pub pressure_gain: f64,
    /// High-frequency limits of the two acoustic shelves.
    pub radiation: f64,
    pub shadow: f64,
}
pub type Paths = [[Ray; 7]; 2];

fn inside(p: DVec3, size: DVec3) -> bool {
    p.is_finite() && p.cmpgt(DVec3::ZERO).all() && p.cmplt(size).all()
}

impl Scene {
    pub fn speed_m_s(&self) -> Result<f64, Error> {
        if !(-20. ..=50.).contains(&self.air_celsius) {
            return Err(Error::Control);
        }
        Ok(331.3 * (1. + self.air_celsius / 273.15).sqrt())
    }

    /// The first path for each ear is direct. The next six follow wall
    /// order, and remain observable even for perfectly absorbing walls.
    pub fn paths(&self, pose: Emission) -> Result<Paths, Error> {
        let c = self.speed_m_s()?;
        let size = DVec3::from(self.size_m);
        let [left, right] = self.ears_m.map(DVec3::from);
        let mouth = DVec3::from(pose.mouth_m);
        let axis = DVec3::from(pose.forward)
            .try_normalize()
            .ok_or(Error::Geometry)?;
        let spacing = left.distance(right);
        if !size.is_finite()
            || size.max_element() > 100.
            || !inside(mouth, size)
            || !inside(left, size)
            || !inside(right, size)
            || !(0.08..=0.25).contains(&spacing)
            || self.walls.iter().any(|g| !(0. ..=1.).contains(g))
        {
            return Err(Error::Geometry);
        }
        let mut paths = [[Ray::default(); 7]; 2];
        for (i, (ear, far)) in [(left, right), (right, left)].into_iter().enumerate() {
            let outward = (ear - far) / spacing;
            for (p, ray) in paths[i].iter_mut().enumerate() {
                let mut image = mouth;
                let mut forward = axis;
                let mut gain = 1.;
                if p > 0 {
                    let wall = p - 1;
                    let k = wall / 2;
                    let plane = if wall % 2 == 0 { 0. } else { size[k] };
                    image[k] = 2. * plane - mouth[k];
                    // Reflect the radiation axis as well as the emitter.
                    forward[k] = -forward[k];
                    gain = self.walls[wall];
                }
                let delta = ear - image;
                let r = delta.length();
                if r < 0.25 {
                    return Err(Error::Geometry);
                }
                let dir = delta / r;
                let facing = forward.dot(dir).clamp(-1., 1.);
                let hidden = outward.dot(dir).clamp(0., 1.);
                *ray = Ray {
                    distance_m: r,
                    delay_samples: r * f64::from(RATE) / c,
                    pressure_gain: gain / r,
                    // Bounded directional approximations. The low-frequency
                    // limit of both shelves is unity.
                    radiation: 0.62 + 0.38 * facing,
                    shadow: 1. - 0.78 * hidden,
                };
            }
        }
        Ok(paths)
    }

    /// Give either one stationary pose or increasing emission keys at
    /// most 10 ms apart. The final pose is held through the last sample.
    /// Output including propagation and filter decay must fit in 60 seconds.
    /// Render once, without peak normalization. A clipped scene is an error.
    pub fn receive(&self, mouth: &[i16], keys: &[Emission]) -> Result<Vec<[i16; 2]>, Error> {
        let rate = f64::from(RATE);
        let n = mouth.len();
        if n == 0
            || n > RATE as usize * 60
            || keys.first().is_none_or(|k| k.sample != 0)
            || keys.last().unwrap().sample as usize >= n
        {
            return Err(Error::Clock);
        }
        if keys.len() > 1 && n - keys.last().unwrap().sample as usize > RATE as usize / 100 {
            return Err(Error::Clock);
        }
        let c = self.speed_m_s()?;
        let radius = DVec3::from(self.ears_m[0]).distance(self.ears_m[1].into()) * 0.5;
        let mut previous = self.paths(keys[0])?;
        // Reserve headroom for the longest enabled path, including
        // motion between keys. 30 ms settles the two causal filters.
        let mut max_delay = 0f64;
        for (i, &key) in keys.iter().enumerate() {
            if i > 0 {
                let a = keys[i - 1];
                let period = key.sample.checked_sub(a.sample).ok_or(Error::Clock)?;
                if period == 0 || period > RATE / 100 {
                    return Err(Error::Clock);
                }
                let dt = f64::from(period) / rate;
                let start = DVec3::from(a.mouth_m);
                let travel = DVec3::from(key.mouth_m) - start;
                if travel.length() > 15. * dt {
                    return Err(Error::Geometry);
                }
                // A chord can pass inside the excluded near field even
                // if both endpoint distances are valid.
                if travel.length_squared() > 0. {
                    for ear in self.ears_m.map(DVec3::from) {
                        let t = (ear - start).dot(travel) / travel.length_squared();
                        if (0.0..1.).contains(&t) && ear.distance(start + t * travel) < 0.25 {
                            return Err(Error::Geometry);
                        }
                    }
                }
            }
            for ray in self
                .paths(key)?
                .iter()
                .flatten()
                .filter(|r| r.pressure_gain > 0.)
            {
                max_delay = max_delay.max(ray.delay_samples);
            }
        }
        let settle = (0.030 * rate).ceil() as usize;
        let total = n + settle + max_delay.ceil() as usize + 1;
        if total > RATE as usize * 60 {
            return Err(Error::Clock);
        }
        let mut sum = vec![[0.; 2]; total];
        // Radiation bends around the talker's head at low frequencies.
        // The listener's turnover depends on the actual ear spacing.
        let pole = |hz: f64| 1. - (-TAU * hz / rate).exp();
        let mut memory = [[Filter::default(); 7]; 2];
        let source_pole = pole(1100.);
        let head_pole = pole(c / (TAU * radius));
        for (i, k) in keys.iter().enumerate() {
            let from = k.sample as usize;
            let (to, next) = if let Some(&next) = keys.get(i + 1) {
                (next.sample as usize, self.paths(next)?)
            } else {
                (n + settle, previous)
            };
            for ear in 0..2 {
                for channel in 0..7 {
                    let a = previous[ear][channel];
                    if a.pressure_gain == 0. {
                        continue;
                    }
                    let b = next[ear][channel];
                    let filter = &mut memory[ear][channel];
                    for j in from..to {
                        let t = (j - from) as f64 / (to - from) as f64;
                        let mix = |a: f64, b: f64| a + (b - a) * t;
                        let delay = mix(a.delay_samples, b.delay_samples);
                        let x = f64::from(mouth.get(j).copied().unwrap_or_default());
                        let y = filter.apply(
                            x,
                            source_pole,
                            head_pole,
                            mix(a.radiation, b.radiation),
                            mix(a.shadow, b.shadow),
                        ) * mix(a.pressure_gain, b.pressure_gain);
                        // Deposit on the arrival clock, preserving the DC
                        // integral across fractional delays and key changes.
                        let pos = j + delay as usize;
                        let frac = delay.fract();
                        sum[pos][ear] += y * (1. - frac);
                        sum[pos + 1][ear] += y * frac;
                    }
                }
            }
            previous = next;
        }
        sum.into_iter()
            .map(|ear| {
                if ear.iter().any(|x| !x.is_finite() || x.abs() >= 32767.5) {
                    return Err(Error::Signal);
                }
                Ok(ear.map(|x| x.round() as i16))
            })
            .collect()
    }
}
#[derive(Clone, Copy, Default)]
struct Filter {
    mouth: f64,
    head: f64,
}
impl Filter {
    fn apply(&mut self, x: f64, alpha: f64, beta: f64, s: f64, h: f64) -> f64 {
        self.mouth += alpha * (x - self.mouth);
        let out = self.mouth + s * (x - self.mouth);
        self.head += beta * (out - self.head);
        self.head + h * (out - self.head)
    }
}
