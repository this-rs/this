//! Exact common-time witness for sources, phoneme samples, animation frames,
//! physics ticks and acoustic paths. No audio resampler or rig motion is implied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    numerator: u128,
    denominator: u128,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    ZeroDenominator,
    Overflow,
    Negative,
    Aliasing,
    DifferentEpoch,
    DifferentCapture,
}
fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}
impl Time {
    pub fn new(n: u128, d: u128) -> Result<Self, Error> {
        if d == 0 {
            return Err(Error::ZeroDenominator);
        }
        let g = gcd(n, d);
        Ok(Self {
            numerator: n / g,
            denominator: d / g,
        })
    }
    #[expect(
        clippy::should_implement_trait,
        reason = "Public checked clock API returns Result and preserves typed errors"
    )]
    pub fn add(self, b: Self) -> Result<Self, Error> {
        let g = gcd(self.denominator, b.denominator);
        let x = b.denominator / g;
        let y = self.denominator / g;
        Self::new(
            self.numerator
                .checked_mul(x)
                .and_then(|n| b.numerator.checked_mul(y).and_then(|m| n.checked_add(m)))
                .ok_or(Error::Overflow)?,
            self.denominator.checked_mul(x).ok_or(Error::Overflow)?,
        )
    }
    #[expect(
        clippy::should_implement_trait,
        reason = "Public checked clock API returns Result and preserves typed errors"
    )]
    pub fn sub(self, b: Self) -> Result<Self, Error> {
        let g = gcd(self.denominator, b.denominator);
        let x = b.denominator / g;
        let y = self.denominator / g;
        let a = self.numerator.checked_mul(x).ok_or(Error::Overflow)?;
        let c = b.numerator.checked_mul(y).ok_or(Error::Overflow)?;
        Self::new(
            a.checked_sub(c).ok_or(Error::Negative)?,
            self.denominator.checked_mul(x).ok_or(Error::Overflow)?,
        )
    }
    pub fn numerator(self) -> u128 {
        self.numerator
    }
    pub fn denominator(self) -> u128 {
        self.denominator
    }
    pub fn ticks(self, rate: u128) -> Result<Self, Error> {
        if rate == 0 {
            return Err(Error::ZeroDenominator);
        }
        let g = gcd(rate, self.denominator);
        Self::new(
            self.numerator
                .checked_mul(rate / g)
                .ok_or(Error::Overflow)?,
            self.denominator / g,
        )
    }
    pub fn floor(self) -> u128 {
        self.numerator / self.denominator
    }
    pub fn nearest(self) -> Result<u128, Error> {
        let n = self.floor();
        let r = self.numerator % self.denominator;
        if r >= self.denominator - r {
            n.checked_add(1).ok_or(Error::Overflow)
        } else {
            Ok(n)
        }
    }
    pub fn fractional(self) -> Self {
        let n = self.numerator % self.denominator;
        let g = gcd(n, self.denominator);
        Self {
            numerator: n / g,
            denominator: self.denominator / g,
        }
    }
    pub fn as_f64(self) -> f64 {
        self.numerator as f64 / self.denominator as f64
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mapping {
    exact_ticks: Time,
    nearest: u128,
    error_ticks: Time,
    containing: u128,
    fraction: Time,
}
impl Mapping {
    pub fn exact_ticks(self) -> Time {
        self.exact_ticks
    }
    pub fn nearest(self) -> u128 {
        self.nearest
    }
    pub fn error_ticks(self) -> Time {
        self.error_ticks
    }
    pub fn containing(self) -> u128 {
        self.containing
    }
    pub fn fraction(self) -> Time {
        self.fraction
    }
}
pub fn map(t: Time, rate: u128) -> Result<Mapping, Error> {
    if rate == 0 {
        return Err(Error::ZeroDenominator);
    }
    let x = t.ticks(rate)?;
    let n = x.nearest()?;
    let here = Time::new(n, 1)?;
    let err = if n >= x.floor() && n > x.floor() {
        here.sub(x)?
    } else {
        x.sub(here)?
    };
    Ok(Mapping {
        exact_ticks: x,
        nearest: n,
        error_ticks: err,
        containing: x.floor(),
        fraction: x.fractional(),
    })
}
pub fn source_sample(sample: u128, rate: u128, emission: Time) -> Result<Time, Error> {
    emission.add(Time::new(sample, rate)?)
}
pub fn arrival(emission: Time, path_mm: u128, speed_mm_s: u128) -> Result<Time, Error> {
    emission.add(Time::new(path_mm, speed_mm_s)?)
}
/// Phase cycles computed modulo one on exact rational clock, not by adding a
/// rounded floating-point phase per sample. Only final sin/cos are floating point.
pub fn phase(t: Time, frequency_hz: Time, sample_rate: u128) -> Result<Time, Error> {
    if sample_rate == 0 {
        return Err(Error::ZeroDenominator);
    }
    if frequency_hz
        .numerator
        .checked_mul(2)
        .ok_or(Error::Overflow)?
        >= sample_rate
            .checked_mul(frequency_hz.denominator)
            .ok_or(Error::Overflow)?
    {
        return Err(Error::Aliasing);
    }
    let g = gcd(t.numerator, frequency_hz.denominator);
    let h = gcd(frequency_hz.numerator, t.denominator);
    let num = (t.numerator / g)
        .checked_mul(frequency_hz.numerator / h)
        .ok_or(Error::Overflow)?;
    let den = (t.denominator / h)
        .checked_mul(frequency_hz.denominator / g)
        .ok_or(Error::Overflow)?;
    Time::new(num % den, den)
}
/// Host-declared stream identity and clock generation. A new capture session,
/// restart or clock reset must use a different epoch. No wall-clock authority implied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamEpoch {
    pub stream_id: u128,
    pub epoch: u64,
}
/// Exact offset on a host-declared monotonic clock. Capture ID is not a timestamp.
/// Equal offsets on different epochs/captures do not prove correspondence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapturedTime {
    epoch: StreamEpoch,
    capture_id: u64,
    offset: Time,
}
impl CapturedTime {
    pub fn new(epoch: StreamEpoch, capture_id: u64, offset: Time) -> Self {
        Self {
            epoch,
            capture_id,
            offset,
        }
    }
    pub fn epoch(self) -> StreamEpoch {
        self.epoch
    }
    pub fn capture_id(self) -> u64 {
        self.capture_id
    }
    pub fn offset(self) -> Time {
        self.offset
    }
    pub fn elapsed_since(self, prior: Self) -> Result<Time, Error> {
        if self.epoch != prior.epoch {
            return Err(Error::DifferentEpoch);
        }
        self.offset.sub(prior.offset)
    }
    pub fn same_capture(self, other: Self) -> Result<(), Error> {
        if self.epoch != other.epoch {
            return Err(Error::DifferentEpoch);
        }
        if self.capture_id != other.capture_id {
            return Err(Error::DifferentCapture);
        }
        Ok(())
    }
    pub fn source_sample(self, sample: u128, rate: u128) -> Result<Self, Error> {
        Ok(Self {
            offset: source_sample(sample, rate, self.offset)?,
            ..self
        })
    }
    pub fn arrival(self, path_mm: u128, speed_mm_s: u128) -> Result<Self, Error> {
        Ok(Self {
            offset: arrival(self.offset, path_mm, speed_mm_s)?,
            ..self
        })
    }
    /// Arithmetic-only mapping. For an identity-bound receipt use map_capture.
    pub fn map(self, rate: u128) -> Result<Mapping, Error> {
        map(self.offset, rate)
    }
    pub fn map_capture(self, rate: u128) -> Result<MappedCapture, Error> {
        Ok(MappedCapture {
            stamp: self,
            rate,
            mapping: self.map(rate)?,
        })
    }
}
/// Verified rational mapping bound to the exact host-declared capture and rate.
/// Not a proof that a sensor actually produced the declared capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MappedCapture {
    stamp: CapturedTime,
    rate: u128,
    mapping: Mapping,
}
impl MappedCapture {
    pub fn stamp(self) -> CapturedTime {
        self.stamp
    }
    pub fn rate(self) -> u128 {
        self.rate
    }
    pub fn mapping(self) -> Mapping {
        self.mapping
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_epochs_and_rates_are_not_interchangeable() {
        let epoch = StreamEpoch {
            stream_id: 9,
            epoch: 1,
        };
        let t = CapturedTime::new(epoch, 42, Time::new(1, 2).unwrap());
        let a = t.source_sample(480, 48000).unwrap();
        assert_eq!(a.capture_id(), 42);
        assert_eq!(a.epoch(), epoch);
        assert_eq!(a.elapsed_since(t).unwrap(), Time::new(1, 100).unwrap());
        assert_eq!(a.same_capture(t), Ok(()));
        let bound = a.map_capture(48000).unwrap();
        assert_eq!(bound.stamp(), a);
        assert_eq!(bound.rate(), 48000);
        assert_eq!(bound.mapping().nearest(), 24480);
        assert_eq!(t.map_capture(0), Err(Error::ZeroDenominator));
        let b = CapturedTime::new(
            StreamEpoch {
                stream_id: 9,
                epoch: 2,
            },
            42,
            a.offset(),
        );
        assert_eq!(b.elapsed_since(t), Err(Error::DifferentEpoch));
        assert_eq!(b.same_capture(t), Err(Error::DifferentEpoch));
        let c = CapturedTime::new(epoch, 43, a.offset());
        assert_eq!(c.same_capture(t), Err(Error::DifferentCapture));
        assert_eq!(c.elapsed_since(t), Ok(Time::new(1, 100).unwrap()));
        assert_eq!(t.offset().ticks(0), Err(Error::ZeroDenominator));
        assert_eq!(t.source_sample(1, 0), Err(Error::ZeroDenominator));
        assert_eq!(t.arrival(1, 0), Err(Error::ZeroDenominator));
        assert_eq!(t.map(0), Err(Error::ZeroDenominator));
        assert_eq!(
            Time::new(u128::MAX, 1).unwrap().ticks(2),
            Err(Error::Overflow)
        );
        let x = Time::new(6, 8).unwrap();
        assert_eq!((x.numerator(), x.denominator()), (3, 4));
    }
    #[test]
    fn propagation_exact_samples() {
        let t = Time::new(1, 10).unwrap();
        let a = arrival(t, 3000, 343000).unwrap();
        let b = arrival(t, 5000, 343000).unwrap();
        assert_eq!(map(a, 48000).unwrap().nearest, 5220);
        assert_eq!(map(b, 48000).unwrap().nearest, 5500);
        assert_eq!(b.sub(a).unwrap(), Time::new(2, 343).unwrap());
    }
    #[test]
    fn all_rates_no_accumulation() {
        let n = 50_467;
        let t = source_sample(n, 22050, Time::new(0, 1).unwrap()).unwrap();
        let m = map(t, 48000).unwrap();
        assert_eq!(m.exact_ticks, Time::new(n * 320, 147).unwrap());
        assert!(m.error_ticks.as_f64() <= 0.5);
        let big = source_sample(22050 * 3600 * 6, 22050, Time::new(0, 1).unwrap()).unwrap();
        assert_eq!(map(big, 48000).unwrap().nearest, 48000 * 3600 * 6);
        assert_eq!(map(big, 30).unwrap().nearest, 30 * 3600 * 6);
    }
    #[test]
    fn frame_boundary() {
        let t = source_sample(2398, 22050, Time::new(0, 1).unwrap()).unwrap();
        let p = map(t, 30).unwrap();
        assert_eq!(p.containing, 3);
        assert_eq!(p.exact_ticks, Time::new(2398, 735).unwrap());
        let mut before = 0;
        for n in 0..50_467 {
            let q = map(
                source_sample(n, 22050, Time::new(0, 1).unwrap()).unwrap(),
                48000,
            )
            .unwrap();
            assert!(q.nearest >= before);
            assert!(q.error_ticks.as_f64() <= 0.5);
            before = q.nearest
        }
    }
    #[test]
    fn rounding_ties_and_invalid() {
        assert_eq!(map(Time::new(1, 2).unwrap(), 1).unwrap().nearest, 1);
        assert!(map(Time::new(1, 1).unwrap(), 0).is_err());
        assert!(Time::new(1, 0).is_err());
        assert!(
            phase(
                Time::new(0, 1).unwrap(),
                Time::new(24000, 1).unwrap(),
                48000
            )
            .is_err()
        );
        assert!(
            Time::new(1, 1)
                .unwrap()
                .sub(Time::new(2, 1).unwrap())
                .is_err()
        );
    }
    #[test]
    fn coherent_cross_term_not_independent_sum() {
        let rate = 48000;
        let f = Time::new(500, 1).unwrap();
        let delay = Time::new(2, 343).unwrap();
        let phi = phase(delay, f, rate).unwrap().as_f64() * std::f64::consts::TAU;
        let (a, b) = (0.2, 0.1);
        let mut actual = 0.;
        for n in 0..48000 {
            let t = Time::new(n, rate).unwrap();
            let p = phase(t, f, rate).unwrap().as_f64() * std::f64::consts::TAU;
            actual += (a * p.sin() + b * (p - phi).sin()).powi(2) / rate as f64;
        }
        let expected = 0.5 * (a * a + b * b + 2. * a * b * phi.cos());
        assert!((actual - expected).abs() < 1e-12);
        assert!((actual - 0.5 * (a * a + b * b)).abs() > 0.005);
    }
}
