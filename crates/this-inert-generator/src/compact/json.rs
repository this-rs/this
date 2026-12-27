//! Compact JSON for local plans. This private view is never handed to a non-JSON
//! serializer. The public Serialize impl remains the canonical reference.
use super::{Action, CompactPlan, empty_candidate};
use crate::MAX_PORTS;
use serde::{Serialize, Serializer, ser::SerializeSeq};
use serde_json::value::{RawValue, to_raw_value};
use std::cell::OnceCell;

// Avoid setting up fragment tables when a small plan barely repeats any data.
pub(super) const REUSE_FROM: usize = 512;

#[derive(Serialize)]
pub(super) struct JsonPlan<'a> {
    before: &'a str,
    revision: u64,
    alternatives: Ranked<'a>,
    selected: Option<usize>,
}
struct Ranked<'a>(&'a CompactPlan);

impl CompactPlan {
    pub(super) fn json(&self) -> JsonPlan<'_> {
        JsonPlan {
            before: self.before(),
            revision: self.revision(),
            alternatives: Ranked(self),
            selected: self.selected(),
        }
    }

    /// Write the canonical compact JSON in rank order, reusing repeated fragments
    /// on large plans. Use a buffered writer for files and network streams.
    /// Flushes the writer before returning success, including borrowed writers.
    /// On a write or flush error the destination may contain partial output.
    pub fn write_json(&self, mut writer: impl std::io::Write) -> serde_json::Result<()> {
        serde_json::to_writer(&mut writer, &self.json())?;
        writer.flush().map_err(serde_json::Error::io)
    }
}

#[derive(Serialize)]
struct Row<'a> {
    actions: &'a [&'a RawValue],
    prediction: &'a RawValue,
}

struct Prediction {
    peaks: [u8; MAX_PORTS],
    makespan: u8,
    json: Box<RawValue>,
}

impl Serialize for Ranked<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let plan = self.0;
        if plan.len() < REUSE_FROM {
            return plan.alternatives.serialize(serializer);
        }
        let spec = plan.spec();
        let jobs = &spec.jobs;
        // No cache outlives this call. Store at most one action per (start, job).
        let action: Vec<OnceCell<Box<RawValue>>> =
            vec![OnceCell::new(); jobs.len() * usize::from(spec.horizon)];
        let mut actions = Vec::with_capacity(jobs.len());
        let mut slot = empty_candidate(spec, jobs.len());
        // A subset determines the score and sorted finished IDs. For a fixed
        // subset and peak pattern, makespan is nondecreasing in rank order.
        // Retain only the latest prediction per pattern. With six jobs at
        // most nine peak patterns exist for any subset (3 jobs on each of 2 ports).
        let mut predictions: Vec<Vec<Prediction>> =
            (0..1usize << jobs.len()).map(|_| Vec::new()).collect();
        let mut seq = serializer.serialize_seq(Some(plan.len()))?;
        for schedule in &plan.alternatives.ranked {
            let mut mask = 0usize;
            actions.clear();
            for &(start, index) in &schedule.actions[..usize::from(schedule.len)] {
                let j = usize::from(index);
                mask |= 1 << j;
                let key = usize::from(start) * jobs.len() + j;
                let fragment = action[key].get_or_init(|| {
                    to_raw_value(&Action {
                        start,
                        job: jobs[j].id.clone(),
                    })
                    .expect("an action contains only an integer and a string")
                });
                actions.push(fragment.as_ref());
            }
            let cache = &mut predictions[mask];
            let cached = cache.iter().position(|v| v.peaks == schedule.peaks);
            let prediction = match cached {
                Some(i) if cache[i].makespan == schedule.makespan => &cache[i].json,
                _ => {
                    schedule.write_candidate(spec, &mut slot);
                    let value = Prediction {
                        peaks: schedule.peaks,
                        makespan: schedule.makespan,
                        json: to_raw_value(&slot.prediction).map_err(serde::ser::Error::custom)?,
                    };
                    let i = cached.unwrap_or(cache.len());
                    if i == cache.len() {
                        cache.push(value);
                    } else {
                        cache[i] = value;
                    }
                    &cache[i].json
                }
            };
            seq.serialize_element(&Row {
                actions: &actions,
                prediction,
            })?;
        }
        seq.end()
    }
}
