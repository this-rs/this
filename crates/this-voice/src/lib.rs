//! Experimental, N8-conditioned vocal source. No text frontend, sound device,
//! inferred anatomy, training data or persistent state. See README for units.
mod control;
mod tract;
pub use obrain_cognitive::persona::{CognitivePersona, PersonaId};
use this_brain::clock::Time;
pub use this_brain::descent::Descended;
pub use tract::{Geometry, Sample, Source};

pub const RATE: u32 = 44100;
pub const REVISION: &str = "this.voice.n8-coupled/1";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Clock,
    Partition,
    Unsupported,
    Control,
    Solver,
    Geometry,
    Signal,
}

/// Relative controls. Rate is in thousandths, pitch and tract are held
/// separately from the expression, with no identity estimate from a listener.
#[derive(Clone, Copy, Debug)]
pub struct Identity {
    pub pitch_hz: f32,
    pub tract_scale: f32,
    pub seed: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct Intent {
    pub rate_milli: u32,
    pub question: bool,
    pub whisper: bool,
    pub projection: f32,
    pub arousal: f32,
    pub intensity: f32,
}
impl Default for Intent {
    fn default() -> Self {
        Self {
            rate_milli: 1000,
            question: false,
            whisper: false,
            projection: 0.,
            arousal: 0.,
            intensity: 1.,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Span<'a> {
    pub first: u32,
    pub end: u32,
    pub phone: &'a str,
    pub stress: bool,
}
impl Span<'_> {
    fn len(&self) -> u32 {
        self.end - self.first
    }
}

/// A plan borrows the exact dry excitation and schedule together. Geometry
/// must be sampled on output spans, never on a second wall clock.
pub struct Plan<'a> {
    dry: &'a [i16],
    spans: Vec<Span<'a>>,
    identity: Identity,
    intent: Intent,
    widths: Vec<u32>,
    proof: Descended,
}
impl<'a> Plan<'a> {
    pub fn solve(
        dry: &'a [i16],
        schedule: &[Span<'a>],
        identity: Identity,
        intent: Intent,
        persona: &CognitivePersona,
    ) -> Result<Self, Error> {
        if !(0.7..=1.35).contains(&identity.tract_scale)
            || !(85.0..=300.).contains(&identity.pitch_hz)
            || identity.seed == 0
            || !(0.05..=1.5).contains(&intent.intensity)
            || !(0.0..=1.).contains(&intent.projection)
            || !(-1.0..=1.).contains(&intent.arousal)
            || !(650..=1550).contains(&intent.rate_milli)
        {
            return Err(Error::Control);
        }
        if dry.is_empty()
            || dry.len() > 60 * RATE as usize
            || schedule.is_empty()
            || schedule.len() > 8192
        {
            return Err(Error::Clock);
        }
        let mut next = 0;
        let mut spans = Vec::with_capacity(schedule.len());
        let mut end = 0;
        for s in schedule {
            if s.first != next || s.end <= next || s.end as usize > dry.len() {
                return Err(Error::Partition);
            }
            if s.phone == "sil"
                && dry[s.first as usize..s.end as usize]
                    .iter()
                    .any(|&v| v != 0)
            {
                return Err(Error::Signal);
            }
            tract::target(s.phone)?;
            next = s.end;
            let first = end;
            // Round absolute boundaries once. Do not accumulate rounded durations.
            end = Time::new(u128::from(s.end) * 1000, u128::from(intent.rate_milli))
                .and_then(Time::nearest)
                .map_err(|_| Error::Clock)? as u32;
            if end <= first || end > 60 * RATE {
                return Err(Error::Clock);
            }
            spans.push(Span { first, end, ..*s });
        }
        if next as usize != dry.len() || !dry.iter().any(|x| *x != 0) {
            return Err(Error::Partition);
        }
        let (widths, proof) = control::solve(&spans, schedule, dry, intent, persona)?;
        Ok(Self {
            dry,
            spans,
            identity,
            intent,
            widths,
            proof,
        })
    }
    pub fn spans(&self) -> &[Span<'a>] {
        &self.spans
    }
    pub fn proof(&self) -> &Descended {
        &self.proof
    }
    pub fn samples(&self) -> u32 {
        self.spans.last().unwrap().end
    }
    pub fn overlap_radii(&self) -> &[u32] {
        &self.widths
    }
    pub fn source(&self) -> Source<'_> {
        Source::new(self)
    }
}
