//! Bounded first page of the canonical schedule ranking.
use super::{Candidate, Refusal, Schedule, Spec, visit_schedules};
use serde::Serialize;

/// Display data returned by [`preview_eight`]. A preview cannot be committed.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Preview {
    /// Number of alternatives in the full ranking, including abstention.
    pub total: usize,
    /// First `min(total, 8)` alternatives, in the same order as [`crate::CompactPlan::iter`].
    pub candidates: Vec<Candidate>,
}

/// Rank every feasible schedule while keeping only the first eight.
///
/// Includes zero-score schedules and abstention when they rank in the first
/// eight. The full traversal and state budget of [`crate::generate_compact`]
/// apply. A refusal discards the entire preview.
pub fn preview_eight(s: &Spec) -> Result<Preview, Refusal> {
    const LIMIT: usize = 8;
    let mut ranked = [Schedule::default(); LIMIT];
    let mut total: usize = 0;
    let spec = visit_schedules(s, |next| {
        total += 1;
        if total > LIMIT && !next.rank(&ranked[LIMIT - 1]).is_lt() {
            return;
        }

        // The last slot is either free or held by the schedule we're evicting.
        let last = total.min(LIMIT) - 1;
        let pos = ranked[..last].partition_point(|old| !next.rank(old).is_lt());
        ranked.copy_within(pos..last, pos + 1);
        ranked[pos] = next;
    })?;

    // Only expand the retained schedules once the entire traversal succeeds.
    let candidates = ranked[..total.min(LIMIT)]
        .iter()
        .map(|schedule| schedule.candidate(&spec))
        .collect();
    Ok(Preview { total, candidates })
}
