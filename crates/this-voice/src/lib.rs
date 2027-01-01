//! Experimental gesture and N8-conditioned vocal sources. No sound device,
//! inferred anatomy, training data or persistent state. See README for units.
mod control;
#[cfg(feature = "french-values")]
pub mod french;
#[cfg(feature = "listening")]
pub mod listening;
mod oral_load;
pub mod physiology;
pub mod radiation;
mod subglottal;
#[cfg(test)]
mod subglottal_tests;
mod tract;
pub mod vibration;
pub use obrain_cognitive::persona::{CognitivePersona, PersonaId};
use this_brain::clock::Time;
pub use this_brain::descent::Descended;
pub use tract::{Geometry, Sample, Source};

pub const RATE: u32 = 44100;
pub const REVISION: &str = "this.voice.n8-coupled/1";

/// Explicit experimental branches. These describe interventions, not a
/// quality ranking. Every one uses the same solved plan and People clock.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Branch {
    Coupled,
    WithoutDirect,
    WithoutDrive,
    WithoutJetResidual,
    SingleSource,
    Resonances,
    Release,
    Cascade,
    Constriction,
}
impl Branch {
    pub fn revision(self) -> &'static str {
        match self {
            Self::Coupled => REVISION,
            Self::WithoutDirect => "this.voice.without-direct/1",
            Self::WithoutDrive => "this.voice.without-drive/1",
            Self::WithoutJetResidual => "this.voice.without-jet-residual/1",
            Self::SingleSource => "this.voice.single-source/1",
            Self::Resonances => "this.voice.resonances/1",
            Self::Release => "this.voice.release/1",
            Self::Cascade => "this.voice.cascade/1",
            Self::Constriction => "this.voice.constriction/1",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Clock,
    Partition,
    Unsupported,
    Control,
    Solver,
    Geometry,
    Signal,
    MissingExcitation,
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

/// A plan borrows the schedule and optionally the dry excitation. Geometry
/// must be sampled on output spans, never on a second wall clock.
pub struct Plan<'a> {
    dry: Option<&'a [i16]>,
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
        Self::build(Some(dry), schedule, identity, intent, persona)
    }

    /// Render directly from typed sample spans. There is no PCM input,
    /// dry edge cost, storage or dependency on a particular phonemizer.
    pub fn from_gestures(
        schedule: &[Span<'a>],
        identity: Identity,
        intent: Intent,
        persona: &CognitivePersona,
    ) -> Result<Self, Error> {
        Self::build(None, schedule, identity, intent, persona)
    }
    fn build(
        dry: Option<&'a [i16]>,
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
        let length = dry.map_or_else(
            || schedule.last().map_or(0, |s| s.end as usize),
            |b| b.len(),
        );
        if length == 0
            || length > 60 * RATE as usize
            || schedule.is_empty()
            || schedule.len() > 8192
        {
            return Err(Error::Clock);
        }
        let mut next = 0;
        let mut spans = Vec::with_capacity(schedule.len());
        let mut end = 0;
        for s in schedule {
            if s.first != next || s.end <= next || s.end as usize > length {
                return Err(Error::Partition);
            }
            if s.phone == "sil"
                && dry.is_some_and(|b| b[s.first as usize..s.end as usize].iter().any(|&v| v != 0))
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
        if next as usize != length
            || dry.is_some_and(|b| !b.iter().any(|x| *x != 0))
            || !schedule.iter().any(|s| s.phone != "sil")
        {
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
        Source::new(
            self,
            if self.dry.is_some() {
                Branch::Coupled
            } else {
                Branch::Constriction
            },
        )
    }
    pub fn branch(&self, branch: Branch) -> Result<Source<'_>, Error> {
        if self.dry.is_none() && branch.uses_pcm() {
            return Err(Error::MissingExcitation);
        }
        Ok(Source::new(self, branch))
    }
}
impl Branch {
    pub fn uses_pcm(self) -> bool {
        matches!(
            self,
            Self::Coupled | Self::WithoutDirect | Self::WithoutDrive | Self::WithoutJetResidual
        )
    }
}
