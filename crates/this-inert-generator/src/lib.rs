//! Bounded, deterministic virtual port planner. No external actions or policy mutation.
pub mod cdcl_mrv2;
pub mod cdcl_open;
mod compact;
pub mod descent;
pub mod dimacs;
pub mod integral_duality;
pub mod reach;
pub mod symbolic;
pub use compact::{CompactPlan, commit_compact_with, generate_compact};
mod preview;
pub use preview::{Preview, preview_eight};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
const MAX_JOBS: usize = 6;
const MAX_PORTS: usize = 4;
const MAX_HORIZON: usize = 16;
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
    // Feed the same compact JSON bytes to SHA-256 without a second plan-sized buffer.
    use std::io::{BufWriter, Write};
    struct Sink(Sha256);
    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.update(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut sink = Sink(Sha256::new());
    let mut writer = BufWriter::new(&mut sink);
    serde_json::to_writer(&mut writer, v).expect("serializable planner data");
    writer.flush().expect("infallible hash sink");
    drop(writer);
    sink.0
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn valid(s: &Spec) -> bool {
    if s.horizon == 0
        || s.horizon as usize > MAX_HORIZON
        || s.jobs.len() > MAX_JOBS
        || s.capacities.len() > MAX_PORTS
        || s.capacities.is_empty()
    {
        return false;
    }
    // Each port name is copied into every candidate, including unused ports.
    if s.capacities
        .iter()
        .any(|(port, &v)| port.len() > 64 || v == 0 || v > 3)
    {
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
fn canonical(s: &Spec) -> Spec {
    let mut spec = s.clone();
    spec.jobs.sort_by(|a, b| a.id.cmp(&b.id));
    spec
}

pub fn fingerprint(s: &Spec) -> String {
    digest(&canonical(s))
}

/// Expand all alternatives into a mutable [`Plan`]. Use [`generate_compact`]
/// when only selected entries or a streaming serialization are required.
pub fn generate(s: &Spec) -> Result<Plan, Refusal> {
    Ok(generate_compact(s)?.expand())
}

/// Return exactly the selection of [`generate`] without building a plan.
/// This is a read-only preview. Even if a candidate has been found, visiting
/// more than the planner's state budget rejects the whole request.
pub fn best_candidate(s: &Spec) -> Result<Option<Candidate>, Refusal> {
    let mut best: Option<Schedule> = None;
    let spec = visit_schedules(s, |schedule| {
        if schedule.eligible()
            && best
                .as_ref()
                .is_none_or(|current| schedule.rank(current).is_lt())
        {
            best = Some(schedule);
        }
    })?;
    Ok(best.map(|schedule| schedule.candidate(&spec)))
}

// Sort fixed-size schedules before allocating user-facing strings. A rejected
// traversal never materializes a Candidate. Job indices follow lexical id order.
#[derive(Clone, Copy, Debug, Default)]
struct Schedule {
    actions: [(u8, u8); MAX_JOBS],
    len: u8,
    score: u32,
    makespan: u8,
    peaks: [u8; MAX_PORTS],
}

impl Schedule {
    fn eligible(&self) -> bool {
        self.score > 0 && self.len > 0
    }

    // Lower rank wins. Equal-length action lists have identical zero padding.
    fn rank(&self, other: &Self) -> std::cmp::Ordering {
        other
            .score
            .cmp(&self.score)
            .then_with(|| other.len.cmp(&self.len))
            .then_with(|| self.makespan.cmp(&other.makespan))
            .then_with(|| self.actions.cmp(&other.actions))
    }
}

// Both modes use the same validated spec, lexical job indices and traversal.
fn visit_schedules(s: &Spec, mut visit: impl FnMut(Schedule)) -> Result<Spec, Refusal> {
    if !valid(s) {
        return Err(Refusal::InvalidSpec);
    }
    let spec = canonical(s);
    let mut states = 0;
    enumerate(
        &spec,
        0,
        &mut [[0; MAX_HORIZON]; MAX_PORTS],
        Schedule::default(),
        &mut visit,
        &mut states,
    )?;
    Ok(spec)
}

fn enumerate(
    s: &Spec,
    i: usize,
    load: &mut [[u8; MAX_HORIZON]; MAX_PORTS],
    mut chosen: Schedule,
    visit: &mut impl FnMut(Schedule),
    states: &mut u32,
) -> Result<(), Refusal> {
    *states += 1;
    if *states > MAX_STATES {
        return Err(Refusal::BudgetExceeded);
    }
    if i == s.jobs.len() {
        chosen.actions[..usize::from(chosen.len)].sort_unstable();
        visit(chosen);
        return Ok(());
    }
    let j = &s.jobs[i];
    enumerate(s, i + 1, load, chosen, visit, states)?; // Abstention is a real candidate.
    let Some(last) = s.horizon.checked_sub(j.duration) else {
        return Ok(());
    };
    let port = s
        .capacities
        .keys()
        .position(|k| k == &j.port)
        .ok_or(Refusal::InvalidSpec)?;
    let capacity = s.capacities[&j.port];
    for start in j.arrival..=last {
        let end = start + j.duration;
        let range = start as usize..end as usize;
        if load[port][range.clone()].iter().any(|&v| v >= capacity) {
            continue;
        }
        let mut next = chosen;
        next.actions[usize::from(next.len)] = (start, i as u8);
        next.len += 1;
        next.score += u32::from(j.reward);
        next.makespan = next.makespan.max(end);
        for x in &mut load[port][range.clone()] {
            *x += 1;
            next.peaks[port] = next.peaks[port].max(*x);
        }
        enumerate(s, i + 1, load, next, visit, states)?;
        for x in &mut load[port][range] {
            *x -= 1;
        }
    }
    Ok(())
}
/// Tick oracle: independent of planner's interval/load array. Claims and releases model one virtual clock.
pub fn tick_observe(s: &Spec, actions: &[Action]) -> Result<Outcome, Refusal> {
    if !valid(s) {
        return Err(Refusal::InvalidSpec);
    }
    if actions.len() > s.jobs.len() {
        return Err(Refusal::IllegalAction);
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
fn check_origin(s: &Spec, store: &AtomicUnit, revision: u64, before: &str) -> Result<(), Refusal> {
    if !valid(s) {
        return Err(Refusal::InvalidSpec);
    }
    if store.revision != s.revision || revision != s.revision || before != fingerprint(s) {
        return Err(Refusal::Stale);
    }
    Ok(())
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
    check_origin(s, store, p.revision, &p.before)?;
    if !generate_compact(s)?.matches(p) {
        return Err(Refusal::UntrustedPlan);
    }
    let candidate = p
        .selected
        .and_then(|i| p.alternatives.get(i))
        .ok_or(Refusal::NoAction)?;
    finish_commit(s, &p.before, p, candidate.clone(), store, observer)
}

fn finish_commit<F>(
    s: &Spec,
    before: &str,
    plan: &impl Serialize,
    candidate: Candidate,
    store: &mut AtomicUnit,
    observer: F,
) -> Result<Receipt, Refusal>
where
    F: FnOnce(&Spec, &[Action]) -> Result<Outcome, Refusal>,
{
    let next = store.revision.checked_add(1).ok_or(Refusal::Stale)?;
    let actual = observer(s, &candidate.actions)?;
    if actual != candidate.prediction {
        return Err(Refusal::PredictionMismatch);
    }
    let r = Receipt {
        before: before.to_owned(),
        plan_digest: digest(plan),
        selected: candidate,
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
    fn exhausted_revision_never_calls_the_observer() {
        let mut s = spec(vec![j("a", "p", 0, 1, 3)]);
        s.revision = u64::MAX;
        let p = generate(&s).unwrap();
        let mut unit = AtomicUnit {
            revision: s.revision,
            ..Default::default()
        };
        assert_eq!(
            commit_with(&s, &p, &mut unit, |_, _| panic!("no revision left")),
            Err(Refusal::Stale)
        );
        assert_eq!(unit.revision, u64::MAX);
        assert!(unit.receipts.is_empty());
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

pub mod resolve;
