//! Bounded, deterministic virtual port planner. No external actions or policy mutation.
pub mod cdcl_mrv2;
pub mod cdcl_open;
pub mod reach;
pub mod symbolic;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
const MAX_STATES: u32 = 200_000;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub port: String,
    pub arrival: u8,
    pub duration: u8,
    pub reward: u16,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Spec {
    pub revision: u64,
    pub capacities: BTreeMap<String, u8>,
    pub jobs: Vec<Job>,
    pub horizon: u8,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Action {
    pub start: u8,
    pub job: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub score: u32,
    pub finished: Vec<String>,
    pub makespan: u8,
    pub peaks: BTreeMap<String, u8>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub actions: Vec<Action>,
    pub prediction: Outcome,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub before: String,
    pub revision: u64,
    pub alternatives: Vec<Candidate>,
    pub selected: Option<usize>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    InvalidSpec,
    BudgetExceeded,
    NoAction,
    Stale,
    UntrustedPlan,
    IllegalAction,
    PredictionMismatch,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub before: String,
    pub plan_digest: String,
    pub selected: Candidate,
    pub observed: Outcome,
    pub before_revision: u64,
    pub after_revision: u64,
}
#[derive(Debug, Default)]
pub struct AtomicUnit {
    pub revision: u64,
    pub receipts: Vec<Receipt>,
}
fn digest<T: Serialize>(v: &T) -> String {
    Sha256::digest(serde_json::to_vec(v).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn valid(s: &Spec) -> bool {
    if s.horizon == 0
        || s.horizon > 16
        || s.jobs.len() > 6
        || s.capacities.len() > 4
        || s.capacities.is_empty()
    {
        return false;
    }
    if s.capacities.values().any(|&v| v == 0 || v > 3) {
        return false;
    }
    let mut set = BTreeSet::new();
    s.jobs.iter().all(|j| {
        !j.id.is_empty()
            && j.id.len() < 65
            && j.duration > 0
            && j.arrival <= s.horizon
            && s.capacities.contains_key(&j.port)
            && set.insert(&j.id)
    })
}
pub fn fingerprint(s: &Spec) -> String {
    let mut x = s.clone();
    x.jobs.sort_by(|a, b| a.id.cmp(&b.id));
    digest(&x)
}
pub fn generate(s: &Spec) -> Result<Plan, Refusal> {
    if !valid(s) {
        return Err(Refusal::InvalidSpec);
    }
    let jobs = {
        let mut j = s.jobs.iter().collect::<Vec<_>>();
        j.sort_by(|a, b| a.id.cmp(&b.id));
        j
    };
    let mut load = s
        .capacities
        .keys()
        .map(|k| (k.clone(), vec![0; s.horizon as usize]))
        .collect();
    let mut actions = vec![];
    let mut alternatives = vec![];
    let mut states = 0;
    enumerate(
        s,
        &jobs,
        0,
        &mut load,
        &mut actions,
        &mut alternatives,
        &mut states,
    )?;
    alternatives.sort_by(|a, b| {
        b.prediction
            .score
            .cmp(&a.prediction.score)
            .then_with(|| {
                b.prediction
                    .finished
                    .len()
                    .cmp(&a.prediction.finished.len())
            })
            .then_with(|| a.prediction.makespan.cmp(&b.prediction.makespan))
            .then_with(|| a.actions.cmp(&b.actions))
    });
    let selected = alternatives
        .iter()
        .position(|a| a.prediction.score > 0 && !a.actions.is_empty());
    Ok(Plan {
        before: fingerprint(s),
        revision: s.revision,
        alternatives,
        selected,
    })
}
fn enumerate(
    s: &Spec,
    js: &[&Job],
    i: usize,
    load: &mut BTreeMap<String, Vec<u8>>,
    chosen: &mut Vec<Action>,
    out: &mut Vec<Candidate>,
    states: &mut u32,
) -> Result<(), Refusal> {
    *states += 1;
    if *states > MAX_STATES {
        return Err(Refusal::BudgetExceeded);
    }
    if i == js.len() {
        let mut actions = chosen.clone();
        actions.sort();
        let selected = actions
            .iter()
            .map(|a| (a, js.iter().find(|j| j.id == a.job).unwrap()));
        let score = selected.clone().map(|(_, j)| u32::from(j.reward)).sum();
        let makespan = selected
            .clone()
            .map(|(a, j)| a.start + j.duration)
            .max()
            .unwrap_or(0);
        let mut finished = selected.map(|(_, j)| j.id.clone()).collect::<Vec<_>>();
        finished.sort();
        let peaks = load
            .iter()
            .map(|(k, us)| (k.clone(), us.iter().copied().max().unwrap_or(0)))
            .collect();
        out.push(Candidate {
            actions,
            prediction: Outcome {
                score,
                finished,
                makespan,
                peaks,
            },
        });
        return Ok(());
    }
    let j = js[i];
    enumerate(s, js, i + 1, load, chosen, out, states)?; // Legal abstention is a real candidate.
    if let Some(last) = s.horizon.checked_sub(j.duration) {
        for t in j.arrival..=last {
            let end = t + j.duration;
            if load[&j.port][t as usize..end as usize]
                .iter()
                .any(|&v| v >= s.capacities[&j.port])
            {
                continue;
            }
            for x in &mut load.get_mut(&j.port).unwrap()[t as usize..end as usize] {
                *x += 1;
            }
            chosen.push(Action {
                start: t,
                job: j.id.clone(),
            });
            enumerate(s, js, i + 1, load, chosen, out, states)?;
            chosen.pop();
            for x in &mut load.get_mut(&j.port).unwrap()[t as usize..end as usize] {
                *x -= 1;
            }
        }
    }
    Ok(())
}
/// Tick oracle: independent of planner's interval/load array. Claims and releases model one virtual clock.
pub fn tick_observe(s: &Spec, actions: &[Action]) -> Result<Outcome, Refusal> {
    if !valid(s) {
        return Err(Refusal::InvalidSpec);
    }
    let mut active = Vec::<(&Job, u8)>::new();
    let mut finished = vec![];
    let mut peaks = s
        .capacities
        .keys()
        .map(|p| (p.clone(), 0u8))
        .collect::<BTreeMap<_, _>>();
    let all = s
        .jobs
        .iter()
        .map(|j| (j.id.as_str(), j))
        .collect::<BTreeMap<_, _>>();
    let mut seen = BTreeSet::new();
    let mut score = 0;
    let mut makespan = 0;
    for t in 0..=s.horizon {
        active.retain(|(j, end)| {
            if *end == t {
                finished.push(j.id.clone());
                score += u32::from(j.reward);
                makespan = t;
                false
            } else {
                true
            }
        });
        for a in actions.iter().filter(|a| a.start == t) {
            let j = all.get(a.job.as_str()).ok_or(Refusal::IllegalAction)?;
            if !seen.insert(&a.job)
                || t < j.arrival
                || u16::from(t) + u16::from(j.duration) > u16::from(s.horizon)
            {
                return Err(Refusal::IllegalAction);
            }
            if active.iter().filter(|(k, _)| k.port == j.port).count()
                >= s.capacities[&j.port] as usize
            {
                return Err(Refusal::IllegalAction);
            }
            active.push((j, t + j.duration));
            peaks.entry(j.port.clone()).and_modify(|p| {
                *p = (*p).max(active.iter().filter(|(k, _)| k.port == j.port).count() as u8)
            });
        }
    }
    if seen.len() != actions.len() || !active.is_empty() {
        return Err(Refusal::IllegalAction);
    }
    finished.sort();
    Ok(Outcome {
        score,
        finished,
        makespan,
        peaks,
    })
}
/// Single isolated state update; callers retaining evidence must provide their own durable atomic transaction.
pub fn commit_with<F>(
    s: &Spec,
    p: &Plan,
    store: &mut AtomicUnit,
    observer: F,
) -> Result<Receipt, Refusal>
where
    F: FnOnce(&Spec, &[Action]) -> Result<Outcome, Refusal>,
{
    if store.revision != s.revision || p.revision != s.revision || p.before != fingerprint(s) {
        return Err(Refusal::Stale);
    }
    if generate(s)? != *p {
        return Err(Refusal::UntrustedPlan);
    }
    let candidate = p
        .selected
        .and_then(|i| p.alternatives.get(i))
        .ok_or(Refusal::NoAction)?;
    let actual = observer(s, &candidate.actions)?;
    if actual != candidate.prediction {
        return Err(Refusal::PredictionMismatch);
    }
    let next = store.revision.checked_add(1).ok_or(Refusal::Stale)?;
    let r = Receipt {
        before: p.before.clone(),
        plan_digest: digest(p),
        selected: candidate.clone(),
        observed: actual,
        before_revision: store.revision,
        after_revision: next,
    };
    store.receipts.push(r.clone());
    store.revision = next;
    Ok(r)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn j(id: &str, port: &str, a: u8, d: u8, r: u16) -> Job {
        Job {
            id: id.into(),
            port: port.into(),
            arrival: a,
            duration: d,
            reward: r,
        }
    }
    fn spec(jobs: Vec<Job>) -> Spec {
        Spec {
            revision: 17,
            capacities: BTreeMap::from([("p".into(), 1), ("q".into(), 2)]),
            horizon: 4,
            jobs,
        }
    }
    #[test]
    fn full_generation_deterministic_and_independently_replayed() {
        let mut s = spec(vec![
            j("b", "p", 0, 2, 7),
            j("a", "p", 0, 3, 5),
            j("c", "q", 1, 1, 2),
        ]);
        let p = generate(&s).unwrap();
        assert!(p.alternatives.len() > 2);
        assert_eq!(p.alternatives[0].prediction.score, 9);
        for x in &p.alternatives {
            assert_eq!(tick_observe(&s, &x.actions).unwrap(), x.prediction)
        }
        s.jobs.reverse();
        assert_eq!(generate(&s).unwrap(), p);
    }
    #[test]
    fn unseen_case_multiple_ports_and_threshold() {
        let s = spec(vec![
            j("x", "p", 2, 2, 8),
            j("y", "q", 1, 3, 11),
            j("z", "q", 0, 4, 13),
            j("w", "p", 1, 2, 3),
        ]);
        let p = generate(&s).unwrap();
        let mut u = AtomicUnit {
            revision: 17,
            ..Default::default()
        };
        let r = commit_with(&s, &p, &mut u, tick_observe).unwrap();
        assert_eq!(r.observed.score, 32);
        assert_eq!(r.observed.peaks["q"], 2);
        assert_eq!(u.revision, 18);
        assert_eq!(u.receipts, vec![r]);
        assert_eq!(
            commit_with(&s, &p, &mut u, tick_observe),
            Err(Refusal::Stale)
        );
    }
    #[test]
    fn conflicting_schedule_and_mutant_observation_refused() {
        let s = spec(vec![j("a", "p", 0, 2, 3), j("b", "p", 0, 2, 9)]);
        let p = generate(&s).unwrap();
        let mut u = AtomicUnit {
            revision: 17,
            ..Default::default()
        };
        assert_eq!(
            tick_observe(
                &s,
                &[
                    Action {
                        start: 0,
                        job: "a".into()
                    },
                    Action {
                        start: 1,
                        job: "b".into()
                    }
                ]
            ),
            Err(Refusal::IllegalAction)
        );
        assert_eq!(
            commit_with(&s, &p, &mut u, |s, a| {
                let mut o = tick_observe(s, a)?;
                o.score += 1;
                Ok(o)
            }),
            Err(Refusal::PredictionMismatch)
        );
        assert_eq!((u.revision, u.receipts.len()), (17, 0));
    }
    #[test]
    fn abstention_has_no_commit() {
        let s = spec(vec![j("a", "p", 3, 2, 3)]);
        let p = generate(&s).unwrap();
        assert_eq!(p.selected, None);
        assert_eq!(p.alternatives.len(), 1);
        let mut u = AtomicUnit {
            revision: 17,
            ..Default::default()
        };
        assert_eq!(
            commit_with(&s, &p, &mut u, |_, _| panic!(
                "abstention must not touch the runtime"
            )),
            Err(Refusal::NoAction)
        );
    }
}

#[cfg(feature = "harness")]
pub mod harness;

#[cfg(feature = "harness")]
pub mod cognitive_entry;

#[cfg(feature = "harness")]
pub mod cdcl_mrv2_harness;

#[cfg(feature = "harness")]
pub mod route;

#[cfg(feature = "harness")]
pub mod constraints;
