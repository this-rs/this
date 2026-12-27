//! Keep ranked schedules in memory and expand only the requested alternatives.
mod json;
use super::{
    Action, AtomicUnit, Candidate, Outcome, Plan, Receipt, Refusal, Schedule, Spec, check_origin,
    digest, finish_commit, visit_schedules,
};
use serde::{Serialize, Serializer, ser::SerializeSeq};

/// Complete, immutable result of [`generate_compact`]. Serializes exactly like [`Plan`].
///
/// Only the local generator can construct this type. For data received from a file or
/// a remote host, deserialize a [`Plan`] and verify it with [`crate::commit_with`].
#[derive(Debug, Serialize)]
#[serde(rename = "Plan")]
pub struct CompactPlan {
    before: String,
    revision: u64,
    alternatives: Alternatives,
    selected: Option<usize>,
}

#[derive(Debug)]
struct Alternatives {
    // Jobs are sorted by ID. Every schedule refers to the same immutable table.
    spec: Spec,
    ranked: Vec<Schedule>,
}

impl CompactPlan {
    /// Fingerprint of the scenario before the selected action.
    pub fn before(&self) -> &str {
        &self.before
    }

    /// Revision required for a successful commit.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Number of ranked schedules, including the empty schedule.
    pub fn len(&self) -> usize {
        self.alternatives.ranked.len()
    }

    pub fn is_empty(&self) -> bool {
        self.alternatives.ranked.is_empty()
    }

    /// The same index as [`Plan::selected`], or None if no action has a positive score.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Expand a single alternative without walking through its predecessors.
    pub fn candidate(&self, index: usize) -> Option<Candidate> {
        self.alternatives
            .ranked
            .get(index)
            .map(|s| s.candidate(self.spec()))
    }

    /// Expand one alternative at a time in canonical order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = Candidate> + '_ {
        self.alternatives
            .ranked
            .iter()
            .map(|s| s.candidate(self.spec()))
    }

    pub(crate) fn spec(&self) -> &Spec {
        &self.alternatives.spec
    }

    pub(super) fn expand(self) -> Plan {
        let alternatives = self.iter().collect();
        Plan {
            before: self.before,
            revision: self.revision,
            alternatives,
            selected: self.selected,
        }
    }

    // Public, editable plans must match *every* alternative, including abstentions.
    pub(super) fn matches(&self, plan: &Plan) -> bool {
        if self.selected != plan.selected || self.len() != plan.alternatives.len() {
            return false;
        }
        let mut slot = empty_candidate(self.spec(), 0);
        self.alternatives
            .ranked
            .iter()
            .zip(&plan.alternatives)
            .all(|(s, expected)| {
                s.write_candidate(self.spec(), &mut slot);
                slot == *expected
            })
    }
}

/// Generate the same complete, ordered plan as [`crate::generate`], retaining one
/// copy of job and port names. The same state budget applies to both representations.
pub fn generate_compact(s: &Spec) -> Result<CompactPlan, Refusal> {
    let mut ranked = Vec::new();
    let spec = visit_schedules(s, |schedule| ranked.push(schedule))?;
    ranked.sort_unstable_by(Schedule::rank);
    let selected = ranked.iter().position(Schedule::eligible);
    Ok(CompactPlan {
        before: digest(&spec),
        revision: spec.revision,
        alternatives: Alternatives { spec, ranked },
        selected,
    })
}

fn empty_candidate(spec: &Spec, capacity: usize) -> Candidate {
    Candidate {
        actions: Vec::with_capacity(capacity),
        prediction: Outcome {
            score: 0,
            finished: Vec::with_capacity(capacity),
            makespan: 0,
            peaks: spec.capacities.keys().map(|id| (id.clone(), 0)).collect(),
        },
    }
}

impl Schedule {
    pub(super) fn candidate(&self, spec: &Spec) -> Candidate {
        let mut slot = empty_candidate(spec, usize::from(self.len));
        self.write_candidate(spec, &mut slot);
        slot
    }

    // Reuse strings, vectors and the port map when hashing or verifying a whole plan.
    fn write_candidate(&self, spec: &Spec, slot: &mut Candidate) {
        let len = usize::from(self.len);
        let Candidate {
            actions,
            prediction,
        } = slot;
        actions.resize_with(len, || Action {
            start: 0,
            job: String::new(),
        });
        prediction.finished.resize_with(len, String::new);
        for (i, &(start, j)) in self.actions[..len].iter().enumerate() {
            let id = &spec.jobs[usize::from(j)].id;
            actions[i].start = start;
            actions[i].job.clone_from(id);
            prediction.finished[i].clone_from(id);
        }
        prediction.finished.sort_unstable();
        prediction.score = self.score;
        prediction.makespan = self.makespan;
        for (peak, value) in prediction.peaks.values_mut().zip(self.peaks) {
            *peak = value;
        }
    }
}

impl Serialize for Alternatives {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.ranked.len()))?;
        let mut slot = empty_candidate(&self.spec, 0);
        for schedule in &self.ranked {
            schedule.write_candidate(&self.spec, &mut slot);
            seq.serialize_element(&slot)?;
        }
        seq.end()
    }
}

/// Commit a locally generated plan. As with [`crate::commit_with`], the observer
/// receives the caller's original job order and its result is checked independently.
pub fn commit_compact_with<F>(
    s: &Spec,
    p: &CompactPlan,
    store: &mut AtomicUnit,
    observer: F,
) -> Result<Receipt, Refusal>
where
    F: FnOnce(&Spec, &[Action]) -> Result<Outcome, Refusal>,
{
    check_origin(s, store, p.revision, &p.before)?;
    let candidate = p
        .selected
        .and_then(|i| p.candidate(i))
        .ok_or(Refusal::NoAction)?;
    finish_commit(s, &p.before, &p.json(), candidate, store, observer)
}

#[cfg(test)]
mod checks;
