//! Offline, bounded credit for structurally equivalent acquisition strategies.
//! An immutable borrow keeps the live qualifications pinned through selection.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Manifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve: Option<String>,
    pub sources: Vec<String>,
    pub steps: Vec<usize>,
}

#[derive(Clone, PartialEq, Eq)]
struct Shape<'a> {
    scope: Scope,
    models: &'a [String],
    live: &'a [usize],
    partition: Vec<usize>,
    refining: bool,
    grafted: bool,
    cost: u32,
}

impl<'a> Shape<'a> {
    fn new(study: &'a Study, p: &Experiment, live: &'a [usize], refining: bool) -> Self {
        // Canonical colours in model order. Outcomes, units, context names
        // and the identity of the eventual winner are not match features.
        let mut colours = BTreeMap::new();
        let partition = live
            .iter()
            .map(|&m| {
                let next = colours.len();
                *colours.entry(&p.predictions[m]).or_insert(next)
            })
            .collect();
        let factor = &study.factors[p.factor];
        Self {
            scope: factor.scope,
            models: &factor.models,
            live,
            partition,
            refining,
            grafted: study.grafts.iter().any(|g| g.child == p.factor),
            cost: p.cost,
        }
    }
}

/// A host must authenticate the source studies and their independent controls.
/// No serialized weight or target observation is accepted as credit.
#[derive(Clone)]
pub struct TransferCredit<'a> {
    pub(super) reserve: Option<std::sync::Arc<reserve::Reserve>>,
    pub(super) pins: Vec<String>,
    pub(super) reserved: BTreeSet<&'a str>,
    studies: BTreeSet<&'a str>,
    entries: Vec<(&'a str, Shape<'a>, u32)>,
    pub(super) peers_only: bool,
    pub(super) calibration: Option<allocation::Calibration>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Yield {
    pub(super) trials: u32,
    gain: u32,
    units: u32,
    pub penalty: u32,
}

pub(super) fn sources(j: &Journal) -> impl Iterator<Item = &str> {
    j.log.events.iter().filter_map(|e| match e {
        Event::Refused { source, .. }
        | Event::Failed {
            refusal: Some(source),
            ..
        } => Some(source.as_str()),
        Event::Acquire(r) => Some(r.sample.source.as_str()),
        Event::Review { sample, .. }
        | Event::Failed {
            reading: Some((_, sample)),
            ..
        } => Some(sample.source.as_str()),
        _ => None,
    })
}

impl<'a> TransferCredit<'a> {
    /// Offline admission replays every donor's native proofs and reviews.
    /// No feedback loop: donors themselves must be uncredited studies.
    pub fn from_qualified(donors: &[&'a Journal]) -> Result<Self, String> {
        Self::from_linked(donors, None)
    }

    /// A factor id names an authenticated domain on both sides. A target
    /// factor can only use observations from other domains. Single-domain
    /// donors prevent a within-study dependency on a second engine.
    pub fn from_peer_domains(donors: &[&'a Journal]) -> Result<Self, String> {
        if donors.iter().any(|d| d.log.study.factors.len() != 1) {
            return Err("peer donors require one identified domain".into());
        }
        let mut c = Self::from_qualified(donors)?;
        c.peers_only = true;
        // A restart cannot silently switch to unrestricted transfer, even
        // when all affected candidates happen to have identical scores.
        for pin in &mut c.pins {
            *pin = crate::digest(&("peer-domains/1", &*pin));
        }
        Ok(c)
    }

    /// The group digest alone cannot detect two donors sharing one raw
    /// receipt. Only the monitor owning live links can admit those donors.
    pub(in crate::descent) fn from_linked(
        donors: &[&'a Journal],
        links: Option<&[Vec<&'a str>]>,
    ) -> Result<Self, String> {
        if !(1..=32).contains(&donors.len()) || links.is_some_and(|l| l.len() != donors.len()) {
            return Err("expected 1..32 donor journals".into());
        }
        let mut credit = Self {
            pins: vec![],
            reserved: BTreeSet::new(),
            studies: BTreeSet::new(),
            entries: vec![],
            peers_only: false,
            calibration: None,
            reserve: None,
        };
        for (i, &j) in donors.iter().enumerate() {
            let s = &j.log.study;
            if j.log.transfer.is_some()
                || s.policy != Policy::Adaptive
                || !credit.studies.insert(&s.objective)
                || j.state.iter().any(|f| f.review.is_none())
                || sources(j).any(|x| credit.reserved.contains(x))
            {
                return Err("unqualified, dependent or repeated donor".into());
            }
            let proofs = links.map_or(&[][..], |all| all[i].as_slice());
            if sources(j).any(|p| p.starts_with("this.review/1:")) && proofs.is_empty() {
                return Err("joint review requires the live monitor and its receipt links".into());
            }
            if proofs.iter().any(|p| credit.reserved.contains(p)) {
                return Err("overlapping evidence in joint reviews".into());
            }
            credit.reserved.extend(proofs.iter().copied());
            Journal::restore(s.clone(), &j.checkpoint()?)?;
            credit.pins.push(crate::digest(&j.log));
            credit.reserved.extend(sources(j));
            for state in &j.state {
                let Some(Event::Review {
                    accepted: true,
                    depends,
                    ..
                }) = state.review.and_then(|i| j.log.events.get(i))
                else {
                    return Err("donor qualification is not active".into());
                };
                for (rank, &i) in state.readings.iter().enumerate() {
                    let r = j.reading(i);
                    if !depends.contains(&i)
                        || r.methods.is_empty()
                        || r.after.is_empty()
                        || !r.depends.iter().all(|d| {
                            state.readings.contains(d)
                                || j.state.iter().any(|x| x.review == Some(*d))
                        })
                    {
                        continue;
                    }
                    credit.entries.push((
                        &s.factors[s.pool[r.probe].factor].id,
                        Shape::new(s, &s.pool[r.probe], &r.before, rank != 0),
                        20 * r.refuted.len() as u32 / r.before.len() as u32,
                    ));
                }
            }
        }
        Ok(credit)
    }

    pub(super) fn matches(&self, pins: &[String]) -> bool {
        self.pins == pins
    }

    pub(super) fn check(&self, j: &Journal) -> Result<(), String> {
        if j.log.study.policy != Policy::Adaptive
            || match &self.reserve {
                Some(r) => !r.matches(&j.log.study),
                None => self
                    .calibration
                    .as_ref()
                    .is_some_and(|c| !c.matches(&j.log.study)),
            }
            || self.studies.contains(j.log.study.objective.as_str())
            || j.log
                .transfer
                .as_ref()
                .is_some_and(|m| m.sources != self.pins)
            || sources(j).any(|x| self.reserved.contains(x))
        {
            return Err("overlapping evidence, changed donors or nonadaptive target".into());
        }
        Ok(())
    }

    pub(super) fn score(&self, s: &Study, p: &Experiment, live: &[usize], refining: bool) -> Yield {
        let q = Shape::new(s, p, live, refining);
        let mut result = Yield {
            trials: 0,
            gain: 0,
            units: 0,
            penalty: 10,
        };
        for (domain, shape, gain) in &self.entries {
            if shape == &q && (!self.peers_only || s.factors[p.factor].id != *domain) {
                result.trials += 1;
                result.gain += gain;
                result.units += shape.cost;
            }
        }
        result.penalty = 20 - result.gain.checked_div(result.units).unwrap_or(10);
        result
    }

    pub(super) fn record(&self, j: &mut Journal) {
        if j.log.transfer.is_none() {
            j.reserved = self.reserved.iter().map(|x| x.to_string()).collect();
            j.log.schema = 2;
        }
        j.log
            .transfer
            .get_or_insert_with(|| Manifest {
                reserve: self.reserve.as_ref().map(|_| reserve::VERSION.to_owned()),
                sources: self.pins.clone(),
                steps: vec![],
            })
            .steps
            .push(j.log.events.len());
    }
}
