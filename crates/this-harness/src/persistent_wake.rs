//! Persistent wake: host triggers, deterministic heartbeat and durable resume.
//!
//! Three pieces, all pure apart from the host's [`RecoveryStore`]:
//!
//! 1. **Normalization.** A host event ([`HostEvent`]) or a heartbeat pulse
//!    ([`Heartbeat::pulse`]) becomes one [`Wake`] with a canonical, collision-
//!    resistant deduplication key. The heartbeat is a function of the injected
//!    [`Clock`] only: the same reading always gives the same tick, missed
//!    ticks coalesce into the latest one, and a clock that goes backwards
//!    never produces a new wake.
//! 2. **Deduplication.** A [`WakeLedger`] keeps every accepted wake in a
//!    record stored through the SAME port as run recovery
//!    ([`RecoveryStore`]: atomic compare-and-swap on a revision), under its
//!    own [`RecoveryKey`]. A second delivery of the same event is a
//!    [`Admission::Duplicate`]; the same event id with a different payload
//!    is refused ([`WakeError::Equivocation`]), never silently merged.
//! 3. **Resume.** After a restart, [`decide`] crosses each ledger entry with
//!    the durable phase of the conversation ([`Phase`], from
//!    [`crate::durable::Recovery::phase`]). Only three things are allowed:
//!    start a wake that was never dispatched, replay a step the host declared
//!    explicitly replayable ([`Replay::Idempotent`]) only when the conversation is idle, or skip a wake already
//!    done or cancelled. A dispatched wake whose effect is unknown is
//!    [`Block::UnknownEffect`] until the host reconciles it from its own
//!    effect journal ([`WakeLedger::reconcile`]).
//!
//! Host protocol, in this order:
//! `accept` → `decide` == `Start` → `dispatch(run)` → `Recovery::admit(run)`
//! → run → `Recovery::finish_clean` → `complete(run, phase)`.
//! A crash anywhere after `dispatch` leaves the entry `Dispatched`: that is
//! precisely the window in which an effect may or may not have happened.
//!
//! What this module does NOT do: it does not run anything, does not read a
//! platform clock, does not clear a frozen `InFlight` recovery record, and
//! cannot establish exactly-once execution of effects outside the host. The
//! reconciliation verdict is a host attestation, never model output.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::Clock;
use crate::durable::{Phase, RecoveryKey, RecoveryStore};
use this_agent::evidence::{Declaration, Effect};

/// Version of the stored ledger envelope.
pub const WAKE_FORMAT: u32 = 1;
/// Byte budget of one stored ledger record.
pub const MAX_WAKE_BYTES: usize = 1024 * 1024;
/// Byte budget of one event payload, in canonical JSON.
pub const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
/// Entries kept by a ledger. Beyond, the oldest DONE entries are evicted;
/// pending or dispatched entries are never evicted ([`WakeError::Full`]).
pub const MAX_ENTRIES: usize = 1024;
/// Compare-and-swap attempts before giving up on a contended ledger.
pub const MAX_CAS_ATTEMPTS: u32 = 4;
/// Upper bound of an identifier (source, kind, id, schedule, run).
pub const MAX_IDENTIFIER: usize = 256;

const DOMAIN: &[u8] = b"this-harness/persistent-wake/v1";

/// Why an input was refused before reaching the ledger.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Invalid {
    /// The named field is empty, too long, padded or holds a control char.
    Identifier(&'static str),
    PayloadTooLarge,
    /// A heartbeat period of zero cannot tick.
    Period,
}

#[derive(Debug, Eq, PartialEq)]
pub enum WakeError<E> {
    Store(E),
    Invalid(Invalid),
    /// Same dedup key, different payload: the host delivered two different
    /// events under one id. Neither is accepted in place of the other.
    Equivocation,
    /// No evictable terminal entry left: back-pressure, not data loss.
    Full,
    TooLarge,
    InvalidRecord,
    UnsupportedFormat(u32),
    WrongScope,
    Conflict,
    /// No entry under this dedup key.
    Unknown,
    /// The entry is not in the state this transition requires.
    WrongState,
    RevisionExhausted,
}

fn identifier(field: &'static str, s: &str) -> Result<(), Invalid> {
    if s.is_empty() || s.len() > MAX_IDENTIFIER || s.trim() != s || s.chars().any(char::is_control)
    {
        return Err(Invalid::Identifier(field));
    }
    Ok(())
}

/// What a host observed and authenticated (webhook, schedule, file change…).
/// `source` / `kind` / `id` are set by the host, never by model output.
#[derive(Clone, Debug, PartialEq)]
pub struct HostEvent {
    pub source: String,
    pub kind: String,
    /// The host's delivery-stable id: a redelivery carries the same one.
    pub id: String,
    pub payload: Value,
}

/// A deterministic periodic pulse, aligned on `origin_ms` (civil epoch ms).
///
/// Civil time, not monotonic: a tick number must mean the same thing after a
/// restart, and a monotonic clock has no epoch across processes. The ledger
/// absorbs the cost of that choice: a backwards jump is `Stale`, never a
/// second wake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heartbeat {
    pub schedule: String,
    pub origin_ms: u64,
    pub period_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "snake_case", deny_unknown_fields)]
pub enum WakeSource {
    Trigger {
        source: String,
        kind: String,
        id: String,
    },
    Heartbeat {
        schedule: String,
        tick: u64,
    },
}

/// A normalized wake. Built only by [`HostEvent::normalize`] or
/// [`Heartbeat::pulse`], so its key always matches its content.
#[derive(Clone, Debug, PartialEq)]
pub struct Wake {
    source: WakeSource,
    dedup: String,
    digest: String,
    payload: Value,
}

impl Wake {
    pub fn source(&self) -> &WakeSource {
        &self.source
    }
    /// Hex SHA-256 of the domain-separated, length-prefixed identity.
    pub fn dedup(&self) -> &str {
        &self.dedup
    }
    pub fn payload(&self) -> &Value {
        &self.payload
    }
}

fn hash_fields(fields: &[&[u8]]) -> String {
    let mut h = Sha256::new();
    h.update(DOMAIN);
    for f in fields {
        // Length prefix: ("a:b","c") and ("a","b:c") never collide.
        h.update((f.len() as u64).to_le_bytes());
        h.update(f);
    }
    hex(&h.finalize())
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 0xf) as usize] as char);
    }
    s
}

/// Canonical JSON: object keys sorted, whatever `serde_json` features the
/// final binary unified (`preserve_order` would otherwise change the digest).
fn canonical(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push(b'{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                // Serializing a &str cannot fail.
                out.extend(serde_json::to_vec(k).unwrap_or_default());
                out.push(b':');
                canonical(&map[k], out);
            }
            out.push(b'}');
        }
        Value::Array(items) => {
            out.push(b'[');
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                canonical(v, out);
            }
            out.push(b']');
        }
        scalar => out.extend(serde_json::to_vec(scalar).unwrap_or_default()),
    }
}

fn digest(payload: &Value) -> Result<String, Invalid> {
    let mut bytes = Vec::new();
    canonical(payload, &mut bytes);
    if bytes.len() > MAX_PAYLOAD_BYTES {
        return Err(Invalid::PayloadTooLarge);
    }
    Ok(hash_fields(&[b"payload", &bytes]))
}

impl HostEvent {
    pub fn normalize(self) -> Result<Wake, Invalid> {
        identifier("source", &self.source)?;
        identifier("kind", &self.kind)?;
        identifier("id", &self.id)?;
        let dedup = hash_fields(&[
            b"trigger",
            self.source.as_bytes(),
            self.kind.as_bytes(),
            self.id.as_bytes(),
        ]);
        let digest = digest(&self.payload)?;
        Ok(Wake {
            source: WakeSource::Trigger {
                source: self.source,
                kind: self.kind,
                id: self.id,
            },
            dedup,
            digest,
            payload: self.payload,
        })
    }
}

impl Heartbeat {
    /// The tick due at `now_ms`, or `None` before the origin or on a
    /// non-finite reading. Pure: no state, no side effect.
    pub fn tick_at(&self, now_ms: f64) -> Result<Option<u64>, Invalid> {
        identifier("schedule", &self.schedule)?;
        if self.period_ms == 0 {
            return Err(Invalid::Period);
        }
        if !now_ms.is_finite() || now_ms < self.origin_ms as f64 {
            return Ok(None);
        }
        // Saturating cast: f64 beyond u64 clamps, it does not wrap.
        let elapsed = (now_ms as u64).saturating_sub(self.origin_ms);
        Ok(Some(elapsed / self.period_ms))
    }

    /// The wake of the latest due tick, read from the injected clock. Ticks
    /// skipped while the host slept are NOT replayed one by one: the ledger
    /// sees only the latest, and refuses any tick not above the last one.
    pub fn pulse(&self, clock: &dyn Clock) -> Result<Option<Wake>, Invalid> {
        let Some(tick) = self.tick_at(clock.now_ms())? else {
            return Ok(None);
        };
        let due_ms = self
            .origin_ms
            .saturating_add(tick.saturating_mul(self.period_ms));
        // The payload depends on the tick only, never on the reading.
        let payload = serde_json::json!({
            "schedule": self.schedule,
            "tick": tick,
            "due_ms": due_ms,
        });
        Ok(Some(Wake {
            dedup: hash_fields(&[b"heartbeat", self.schedule.as_bytes(), &tick.to_le_bytes()]),
            digest: digest(&payload)?,
            source: WakeSource::Heartbeat {
                schedule: self.schedule.clone(),
                tick,
            },
            payload,
        }))
    }
}

/// Whether a dispatched step may be run again without reconciliation. Set by
/// the host at dispatch, from what it KNOWS of the step, never inferred later.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Replay {
    Never,
    Idempotent,
}

impl Replay {
    /// Conservative default: only non-empty, entirely read-only declarations
    /// qualify. A Note may change an append-only journal; its declaration
    /// does not by itself prove idempotency.
    pub fn from_declarations(declarations: &[Declaration]) -> Self {
        if !declarations.is_empty() && declarations.iter().all(|d| d.effect == Effect::Read) {
            Replay::Idempotent
        } else {
            Replay::Never
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum EntryState {
    /// Durably recorded, never handed to a run.
    Accepted,
    /// Handed to `run`. Its effects are unknown until completed or reconciled.
    Dispatched {
        run: String,
        replay: Replay,
    },
    Done,
    /// Cancelled before dispatch. No run or effects are claimed.
    Cancelled,
}

impl EntryState {
    fn terminal(&self) -> bool {
        matches!(self, Self::Done | Self::Cancelled)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub seq: u64,
    pub source: WakeSource,
    pub digest: String,
    /// Kept until done or cancelled; dropped at that terminal transition.
    pub payload: Option<Value>,
    pub state: EntryState,
}

/// What the host's own effect journal says about a dispatched run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verdict {
    /// Proven not started: the wake goes back to `Accepted`.
    NoEffect,
    /// Proven applied in full: the wake is `Done`.
    Applied,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Admission {
    New {
        dedup: String,
    },
    Duplicate {
        dedup: String,
        state: EntryState,
    },
    /// A heartbeat tick not above the last accepted one (redelivery,
    /// backwards clock): nothing to do.
    Stale {
        schedule: String,
        last: u64,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Block {
    /// A run was handed this wake and may have acted: only the host's
    /// reconciliation unblocks it.
    UnknownEffect { run: String },
    /// Another run holds the conversation: wait, do not start beside it.
    Busy { run: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Resume {
    Start,
    /// Explicitly replayable step of `run`: dispatch again under a new run.
    Replay {
        run: String,
    },
    Skip,
    Blocked(Block),
}

/// The resume rule. Pure: the same entry and phase always decide the same.
pub fn decide(entry: &Entry, phase: &Phase) -> Resume {
    match (&entry.state, phase) {
        (EntryState::Done | EntryState::Cancelled, _) => Resume::Skip,
        (EntryState::Accepted, Phase::Idle) => Resume::Start,
        (EntryState::Accepted, Phase::InFlight { run }) => {
            Resume::Blocked(Block::Busy { run: run.clone() })
        }
        (
            EntryState::Dispatched {
                run,
                replay: Replay::Idempotent,
            },
            Phase::Idle,
        ) => Resume::Replay { run: run.clone() },
        (
            EntryState::Dispatched {
                replay: Replay::Idempotent,
                ..
            },
            Phase::InFlight { run },
        ) => Resume::Blocked(Block::Busy { run: run.clone() }),
        // Idle does not prove the run never acted: it may have crashed
        // between dispatch and admission, or between finish and complete.
        (
            EntryState::Dispatched {
                run,
                replay: Replay::Never,
            },
            _,
        ) => Resume::Blocked(Block::UnknownEffect { run: run.clone() }),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    format: u32,
    /// Distinguishes this record from a run-recovery record under one store.
    ledger: String,
    key: RecoveryKey,
    revision: u64,
    next_seq: u64,
    entries: BTreeMap<String, Entry>,
    ticks: BTreeMap<String, u64>,
}

const LEDGER: &str = "persistent_wake";

/// The durable deduplication ledger of one conversation's wakes. Use a key
/// distinct from the conversation's run-recovery key. The host authenticates the
/// principal and scope and supplies opaque payload references only: payloads
/// are stored while pending. Under the same key the
/// two records refuse each other ([`WakeError::InvalidRecord`]).
pub struct WakeLedger<'a, S: RecoveryStore> {
    store: &'a S,
    record: Record,
}

fn valid_key(key: &RecoveryKey) -> bool {
    identifier("principal", &key.principal).is_ok()
        && identifier("scope", &key.scope).is_ok()
        && identifier("conversation", &key.conversation).is_ok()
}

impl<'a, S: RecoveryStore> WakeLedger<'a, S> {
    /// Open the ledger, creating an empty one if none exists. Two processes
    /// racing to create converge on the same record.
    pub async fn open(store: &'a S, key: RecoveryKey) -> Result<Self, WakeError<S::Error>> {
        if !valid_key(&key) {
            return Err(WakeError::Invalid(Invalid::Identifier("key")));
        }
        for _ in 0..MAX_CAS_ATTEMPTS {
            if let Some(record) = Self::load(store, &key).await? {
                return Ok(Self { store, record });
            }
            let record = Record {
                format: WAKE_FORMAT,
                ledger: LEDGER.into(),
                key: key.clone(),
                revision: 1,
                next_seq: 0,
                entries: BTreeMap::new(),
                ticks: BTreeMap::new(),
            };
            if Self::commit(store, None, &record).await? {
                return Ok(Self { store, record });
            }
        }
        Err(WakeError::Conflict)
    }

    async fn load(store: &S, key: &RecoveryKey) -> Result<Option<Record>, WakeError<S::Error>> {
        let Some(bytes) = store.load(key).await.map_err(WakeError::Store)? else {
            return Ok(None);
        };
        if bytes.len() > MAX_WAKE_BYTES {
            return Err(WakeError::TooLarge);
        }
        #[derive(Deserialize)]
        struct Header {
            format: u32,
        }
        let header: Header =
            serde_json::from_slice(&bytes).map_err(|_| WakeError::InvalidRecord)?;
        if header.format != WAKE_FORMAT {
            return Err(WakeError::UnsupportedFormat(header.format));
        }
        let record: Record =
            serde_json::from_slice(&bytes).map_err(|_| WakeError::InvalidRecord)?;
        if record.ledger != LEDGER || record.revision == 0 {
            return Err(WakeError::InvalidRecord);
        }
        if record.key != *key {
            return Err(WakeError::WrongScope);
        }
        Ok(Some(record))
    }

    async fn commit(
        store: &S,
        expected: Option<u64>,
        record: &Record,
    ) -> Result<bool, WakeError<S::Error>> {
        let bytes = serde_json::to_vec(record).map_err(|_| WakeError::InvalidRecord)?;
        if bytes.len() > MAX_WAKE_BYTES {
            return Err(WakeError::TooLarge);
        }
        store
            .compare_and_swap(&record.key, expected, record.revision, &bytes)
            .await
            .map_err(WakeError::Store)
    }

    /// Reload after a conflict or an ambiguous store error. Never retry the
    /// effect on the strength of a store error: reload and decide again.
    pub async fn reload(&mut self) -> Result<(), WakeError<S::Error>> {
        self.record = Self::load(self.store, &self.record.key)
            .await?
            .ok_or(WakeError::InvalidRecord)?;
        Ok(())
    }

    /// Apply `change` to a copy of the current record and publish it with
    /// CAS, reloading and re-deciding on contention. `change` returns the
    /// answer, and whether anything must be written.
    async fn update<T>(
        &mut self,
        mut change: impl FnMut(&mut Record) -> Result<(T, bool), WakeError<S::Error>>,
    ) -> Result<T, WakeError<S::Error>> {
        for _ in 0..MAX_CAS_ATTEMPTS {
            let mut next = self.record.clone();
            let (answer, write) = change(&mut next)?;
            if !write {
                return Ok(answer);
            }
            next.revision = next
                .revision
                .checked_add(1)
                .ok_or(WakeError::RevisionExhausted)?;
            if Self::commit(self.store, Some(self.record.revision), &next).await? {
                self.record = next;
                return Ok(answer);
            }
            self.reload().await?;
        }
        Err(WakeError::Conflict)
    }

    /// Durably record a wake, once. The host must not acknowledge the event
    /// to its sender before this returns `New` or `Duplicate`.
    pub async fn accept(&mut self, wake: Wake) -> Result<Admission, WakeError<S::Error>> {
        self.update(|record| {
            if let Some(entry) = record.entries.get(&wake.dedup) {
                if entry.digest != wake.digest {
                    return Err(WakeError::Equivocation);
                }
                return Ok((
                    Admission::Duplicate {
                        dedup: wake.dedup.clone(),
                        state: entry.state.clone(),
                    },
                    false,
                ));
            }
            if let WakeSource::Heartbeat { schedule, tick } = &wake.source {
                if let Some(&last) = record.ticks.get(schedule)
                    && *tick <= last
                {
                    return Ok((
                        Admission::Stale {
                            schedule: schedule.clone(),
                            last,
                        },
                        false,
                    ));
                }
                record.ticks.insert(schedule.clone(), *tick);
            }
            while record.entries.len() >= MAX_ENTRIES {
                let oldest_terminal = record
                    .entries
                    .iter()
                    .filter(|(_, e)| e.state.terminal())
                    .min_by_key(|(_, e)| e.seq)
                    .map(|(k, _)| k.clone())
                    .ok_or(WakeError::Full)?;
                record.entries.remove(&oldest_terminal);
            }
            let seq = record.next_seq;
            record.next_seq = seq.checked_add(1).ok_or(WakeError::RevisionExhausted)?;
            record.entries.insert(
                wake.dedup.clone(),
                Entry {
                    seq,
                    source: wake.source.clone(),
                    digest: wake.digest.clone(),
                    payload: Some(wake.payload.clone()),
                    state: EntryState::Accepted,
                },
            );
            Ok((
                Admission::New {
                    dedup: wake.dedup.clone(),
                },
                true,
            ))
        })
        .await
    }

    /// Hand an accepted wake to `run`, BEFORE `Recovery::admit(run)`.
    pub async fn dispatch(
        &mut self,
        dedup: &str,
        run: &str,
        replay: Replay,
    ) -> Result<(), WakeError<S::Error>> {
        identifier("run", run).map_err(WakeError::Invalid)?;
        self.transition(dedup, |state| match state {
            EntryState::Accepted => Ok(EntryState::Dispatched {
                run: run.into(),
                replay,
            }),
            _ => Err(WakeError::WrongState),
        })
        .await
    }

    /// Hand an explicitly replayable step of `previous` to a fresh run only
    /// with a currently Idle Recovery. The host still needs Recovery::admit
    /// before executing: the checkpoint and wake use distinct CAS keys.
    pub async fn replay(
        &mut self,
        dedup: &str,
        previous: &str,
        run: &str,
        phase: &Phase,
    ) -> Result<(), WakeError<S::Error>> {
        if *phase != Phase::Idle {
            return Err(WakeError::WrongState);
        }
        identifier("run", run).map_err(WakeError::Invalid)?;
        self.transition(dedup, |state| match state {
            EntryState::Dispatched {
                run: r,
                replay: Replay::Idempotent,
            } if r == previous && r != run => Ok(EntryState::Dispatched {
                run: run.into(),
                replay: Replay::Idempotent,
            }),
            _ => Err(WakeError::WrongState),
        })
        .await
    }

    /// Cancel solely a pending wake. An already dispatched run may have
    /// acted; cancellation cannot clear its evidence or replace reconciliation.
    pub async fn cancel_pending(&mut self, dedup: &str) -> Result<(), WakeError<S::Error>> {
        self.update(|record| {
            let entry = record.entries.get_mut(dedup).ok_or(WakeError::Unknown)?;
            match entry.state {
                EntryState::Accepted => {
                    entry.state = EntryState::Cancelled;
                    entry.payload = None;
                    Ok(((), true))
                }
                EntryState::Cancelled => Ok(((), false)),
                _ => Err(WakeError::WrongState),
            }
        })
        .await
    }

    /// Mark done after the run's recovery record went back to `Idle` through
    /// `finish_clean`. While the conversation is still `InFlight`, refused.
    pub async fn complete(
        &mut self,
        dedup: &str,
        run: &str,
        phase: &Phase,
    ) -> Result<(), WakeError<S::Error>> {
        if *phase != Phase::Idle {
            return Err(WakeError::WrongState);
        }
        self.transition(dedup, |state| match state {
            EntryState::Dispatched { run: r, .. } if r == run => Ok(EntryState::Done),
            _ => Err(WakeError::WrongState),
        })
        .await
    }

    /// Apply the host's reconciliation of a dispatched run.
    pub async fn reconcile(
        &mut self,
        dedup: &str,
        run: &str,
        verdict: Verdict,
    ) -> Result<(), WakeError<S::Error>> {
        self.transition(dedup, |state| match state {
            EntryState::Dispatched { run: r, .. } if r == run => Ok(match verdict {
                Verdict::NoEffect => EntryState::Accepted,
                Verdict::Applied => EntryState::Done,
            }),
            _ => Err(WakeError::WrongState),
        })
        .await
    }

    async fn transition(
        &mut self,
        dedup: &str,
        next: impl Fn(&EntryState) -> Result<EntryState, WakeError<S::Error>>,
    ) -> Result<(), WakeError<S::Error>> {
        self.update(|record| {
            let entry = record.entries.get_mut(dedup).ok_or(WakeError::Unknown)?;
            entry.state = next(&entry.state)?;
            if entry.state.terminal() {
                entry.payload = None;
            }
            Ok(((), true))
        })
        .await
    }

    pub fn entry(&self, dedup: &str) -> Option<&Entry> {
        self.record.entries.get(dedup)
    }

    pub fn revision(&self) -> u64 {
        self.record.revision
    }

    /// The resume decision for every entry not terminal, in acceptance order.
    pub fn resume_plan(&self, phase: &Phase) -> Vec<(String, Resume)> {
        let mut open: Vec<(&String, &Entry)> = self
            .record
            .entries
            .iter()
            .filter(|(_, e)| !e.state.terminal())
            .collect();
        open.sort_by_key(|(_, e)| e.seq);
        open.into_iter()
            .map(|(k, e)| (k.clone(), decide(e, phase)))
            .collect()
    }
}
