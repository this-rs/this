//! Persistent wake: duplicate events, deterministic heartbeat, restart and
//! resume. Simulated host only: an in-memory CAS store and a fake clock.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    convert::Infallible,
};

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::json;
use this_harness::{
    Clock, Declaration, Sleep,
    durable::{Phase, RecoveryKey, RecoveryStore},
};

use this_harness::persistent_wake::*;

/// Atomic CAS on a revision, like the production contract asks. Two ledgers
/// over one `Mem` are two processes over one durable store.
#[derive(Default)]
struct Mem {
    records: RefCell<BTreeMap<String, (u64, Vec<u8>)>>,
    writes: Cell<usize>,
}

fn id(key: &RecoveryKey) -> String {
    serde_json::to_string(key).unwrap()
}

#[async_trait(?Send)]
impl RecoveryStore for Mem {
    type Error = Infallible;

    async fn load(&self, key: &RecoveryKey) -> Result<Option<Vec<u8>>, Infallible> {
        Ok(self.records.borrow().get(&id(key)).map(|(_, b)| b.clone()))
    }

    async fn compare_and_swap(
        &self,
        key: &RecoveryKey,
        expected: Option<u64>,
        new_revision: u64,
        record: &[u8],
    ) -> Result<bool, Infallible> {
        let mut records = self.records.borrow_mut();
        let current = records.get(&id(key)).map(|(r, _)| *r);
        if current != expected {
            return Ok(false);
        }
        records.insert(id(key), (new_revision, record.to_vec()));
        self.writes.set(self.writes.get() + 1);
        Ok(true)
    }
}

struct FakeClock(Cell<f64>);

impl Clock for FakeClock {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }
    fn sleep(&self, _: u64) -> Option<Sleep> {
        None
    }
}

fn key() -> RecoveryKey {
    RecoveryKey {
        principal: "owner".into(),
        scope: "workspace".into(),
        conversation: "conversation/wake".into(),
    }
}

struct FixedClock;
static AUTHORITY_CLOCK: FixedClock = FixedClock;
impl Clock for FixedClock {
    fn now_ms(&self) -> f64 {
        1000.0
    }
    fn sleep(&self, _: u64) -> Option<Sleep> {
        None
    }
}

async fn grant_for(store: &Mem, key: RecoveryKey) -> WakeGrant {
    let mut owner = WakeOwner::open(store, key, &AUTHORITY_CLOCK).await.unwrap();
    match owner.current_grant().await {
        Ok(grant) => grant,
        Err(WakeError::Disabled) => owner.enable(MAX_GRANT_MS, MAX_GRANT_RUNS).await.unwrap(),
        Err(other) => panic!("fixture authority: {other:?}"),
    }
}

fn event(id: &str, payload: serde_json::Value) -> Wake {
    HostEvent {
        source: "github".into(),
        kind: "push".into(),
        id: id.into(),
        payload,
    }
    .normalize()
    .unwrap()
}

fn beat() -> Heartbeat {
    Heartbeat {
        schedule: "hourly".into(),
        origin_ms: 1_000_000,
        period_ms: 60_000,
    }
}

#[test]
fn a_redelivered_event_is_a_duplicate_even_after_restart() {
    block_on(async {
        let store = Mem::default();
        let wake = event("delivery-1", json!({"ref": "main"}));
        let dedup = wake.dedup().to_string();
        {
            let grant = grant_for(&store, key()).await;
            let mut ledger = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
                .await
                .unwrap();
            assert_eq!(
                ledger.accept(&grant, wake.clone()).await.unwrap(),
                Admission::New {
                    dedup: dedup.clone()
                }
            );
            assert_eq!(
                ledger.accept(&grant, wake.clone()).await.unwrap(),
                Admission::Duplicate {
                    dedup: dedup.clone(),
                    state: EntryState::Accepted
                }
            );
        }
        let writes = store.writes.get();
        // Restart: a new owner reads the durable ledger, nothing in memory.
        let grant = grant_for(&store, key()).await;
        let mut ledger = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
            .await
            .unwrap();
        assert!(matches!(
            ledger.accept(&grant, wake).await.unwrap(),
            Admission::Duplicate { .. }
        ));
        assert_eq!(store.writes.get(), writes, "a duplicate writes nothing");
        assert_eq!(
            ledger.resume_plan(&Phase::Idle).await.unwrap(),
            vec![(dedup, Resume::Start)]
        );
    });
}

#[test]
fn the_same_id_with_another_payload_is_refused_not_merged() {
    block_on(async {
        let store = Mem::default();
        let grant = grant_for(&store, key()).await;
        let mut ledger = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
            .await
            .unwrap();
        ledger
            .accept(
                &grant,
                event("d", json!({"a": 1, "b": [1, {"y": 2, "x": 1}]})),
            )
            .await
            .unwrap();
        // Key order is not content: canonical JSON makes it the same event.
        assert!(matches!(
            ledger
                .accept(
                    &grant,
                    event("d", json!({"b": [1, {"x": 1, "y": 2}], "a": 1}))
                )
                .await
                .unwrap(),
            Admission::Duplicate { .. }
        ));
        assert_eq!(
            ledger.accept(&grant, event("d", json!({"a": 2}))).await,
            Err(WakeError::Equivocation)
        );
    });
}

#[test]
fn identity_fields_cannot_be_shifted_into_each_other() {
    let a = HostEvent {
        source: "a:b".into(),
        kind: "c".into(),
        id: "1".into(),
        payload: json!(null),
    };
    let b = HostEvent {
        source: "a".into(),
        kind: "b:c".into(),
        id: "1".into(),
        payload: json!(null),
    };
    assert_ne!(
        a.normalize().unwrap().dedup(),
        b.normalize().unwrap().dedup()
    );
    let bad = |source: &str| {
        HostEvent {
            source: source.into(),
            kind: "k".into(),
            id: "i".into(),
            payload: json!(null),
        }
        .normalize()
    };
    assert_eq!(bad(""), Err(Invalid::Identifier("source")));
    assert_eq!(bad(" padded"), Err(Invalid::Identifier("source")));
    assert_eq!(bad("line\nbreak"), Err(Invalid::Identifier("source")));
    let big = HostEvent {
        source: "s".into(),
        kind: "k".into(),
        id: "i".into(),
        payload: json!("x".repeat(MAX_PAYLOAD_BYTES)),
    };
    assert_eq!(big.normalize(), Err(Invalid::PayloadTooLarge));
}

#[test]
fn heartbeat_is_deterministic_coalesces_and_never_goes_back() {
    block_on(async {
        let store = Mem::default();
        let grant = grant_for(&store, key()).await;
        let mut ledger = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
            .await
            .unwrap();
        let clock = FakeClock(Cell::new(999_999.0));
        let hb = beat();
        assert_eq!(hb.pulse(&clock), Ok(None), "before origin");

        clock.0.set(1_000_000.0 + 30_000.0);
        let first = hb.pulse(&clock).unwrap().unwrap();
        clock.0.set(1_000_000.0 + 59_999.0);
        assert_eq!(hb.pulse(&clock).unwrap().unwrap(), first, "same tick");
        assert_eq!(
            first.source(),
            &WakeSource::Heartbeat {
                schedule: "hourly".into(),
                tick: 0
            }
        );
        assert!(matches!(
            ledger.accept(&grant, first.clone()).await.unwrap(),
            Admission::New { .. }
        ));
        assert!(matches!(
            ledger.accept(&grant, first.clone()).await.unwrap(),
            Admission::Duplicate { .. }
        ));

        // The host slept ten periods: ONE wake, the latest tick.
        clock.0.set(1_000_000.0 + 10.0 * 60_000.0 + 5.0);
        let late = hb.pulse(&clock).unwrap().unwrap();
        assert_eq!(late.payload()["tick"], 10);
        assert_eq!(late.payload()["due_ms"], 1_600_000);
        assert!(matches!(
            ledger.accept(&grant, late).await.unwrap(),
            Admission::New { .. }
        ));

        // The clock went back (NTP): a lower tick is stale, never a new wake.
        clock.0.set(1_000_000.0 + 3.0 * 60_000.0);
        let back = hb.pulse(&clock).unwrap().unwrap();
        assert_eq!(
            ledger.accept(&grant, back).await.unwrap(),
            Admission::Stale {
                schedule: "hourly".into(),
                last: 10
            }
        );
        // Restart: the last tick is durable too.
        let mut again = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
            .await
            .unwrap();
        clock.0.set(1_000_000.0 + 9.0 * 60_000.0);
        assert!(matches!(
            again
                .accept(&grant, hb.pulse(&clock).unwrap().unwrap())
                .await
                .unwrap(),
            Admission::Stale { last: 10, .. }
        ));

        clock.0.set(f64::NAN);
        assert_eq!(hb.pulse(&clock), Ok(None));
        let zero = Heartbeat {
            period_ms: 0,
            ..beat()
        };
        assert_eq!(zero.pulse(&clock), Err(Invalid::Period));
    });
}

#[test]
fn two_owners_racing_on_one_event_record_it_once() {
    block_on(async {
        let store = Mem::default();
        let grant = grant_for(&store, key()).await;
        let mut a = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
            .await
            .unwrap();
        let mut b = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
            .await
            .unwrap();
        let wake = event("d", json!(1));
        assert!(matches!(
            a.accept(&grant, wake.clone()).await.unwrap(),
            Admission::New { .. }
        ));
        // `b` still holds the old revision: its CAS fails, it reloads and
        // re-decides on the durable state.
        assert!(matches!(
            b.accept(&grant, wake).await.unwrap(),
            Admission::Duplicate { .. }
        ));
        assert_eq!(a.revision(), b.revision());
    });
}

#[test]
fn a_dispatched_wake_with_unknown_effect_is_blocked_until_reconciled() {
    block_on(async {
        let store = Mem::default();
        let wake = event("d", json!({"deploy": true}));
        let dedup = wake.dedup().to_string();
        {
            let grant = grant_for(&store, key()).await;
            let mut ledger = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
                .await
                .unwrap();
            ledger.accept(&grant, wake).await.unwrap();
            ledger
                .dispatch(&dedup, "run-1", Replay::Never)
                .await
                .unwrap();
            // The process dies here, mid-run.
        }
        let mut ledger = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
            .await
            .unwrap();
        let blocked = Resume::Blocked(Block::UnknownEffect {
            run: "run-1".into(),
        });
        let in_flight = Phase::InFlight {
            run: "run-1".into(),
        };
        assert_eq!(
            ledger.resume_plan(&in_flight).await.unwrap(),
            vec![(dedup.clone(), blocked.clone())]
        );
        // Idle is not proof either: the crash may have hit before admission.
        assert_eq!(
            ledger.resume_plan(&Phase::Idle).await.unwrap(),
            vec![(dedup.clone(), blocked)]
        );
        // A second dispatch, a completion while in flight, or a verdict for
        // another run are all refused.
        assert_eq!(
            ledger.dispatch(&dedup, "run-2", Replay::Never).await,
            Err(WakeError::WrongState)
        );
        assert_eq!(
            ledger.complete(&dedup, "run-1", &in_flight).await,
            Err(WakeError::WrongState)
        );
        assert_eq!(
            ledger.reconcile(&dedup, "run-9", Verdict::NoEffect).await,
            Err(WakeError::WrongState)
        );
        assert_eq!(
            ledger.replay(&dedup, "run-1", "run-2", &Phase::Idle).await,
            Err(WakeError::WrongState),
            "not declared replayable"
        );

        // The host's journal proves nothing ran: back to a fresh start.
        ledger
            .reconcile(&dedup, "run-1", Verdict::NoEffect)
            .await
            .unwrap();
        assert_eq!(
            ledger.resume_plan(&Phase::Idle).await.unwrap(),
            vec![(dedup.clone(), Resume::Start)]
        );
        ledger
            .dispatch(&dedup, "run-2", Replay::Never)
            .await
            .unwrap();
        ledger
            .reconcile(&dedup, "run-2", Verdict::Applied)
            .await
            .unwrap();
        assert!(ledger.resume_plan(&Phase::Idle).await.unwrap().is_empty());
        assert_eq!(ledger.entry(&dedup).unwrap().payload, None);
    });
}

#[test]
fn only_an_explicitly_replayable_step_is_replayed() {
    block_on(async {
        assert_eq!(
            Replay::from_declarations(&[Declaration::new("search", this_harness::Effect::Read)]),
            Replay::Idempotent
        );
        assert_eq!(
            Replay::from_declarations(&[
                Declaration::new("search", this_harness::Effect::Read),
                Declaration::new("shell", this_harness::Effect::Exec),
            ]),
            Replay::Never
        );
        assert_eq!(Replay::from_declarations(&[]), Replay::Never);

        let store = Mem::default();
        let grant = grant_for(&store, key()).await;
        let mut ledger = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
            .await
            .unwrap();
        let wake = event("d", json!(null));
        let dedup = wake.dedup().to_string();
        ledger.accept(&grant, wake).await.unwrap();
        ledger
            .dispatch(&dedup, "run-1", Replay::Idempotent)
            .await
            .unwrap();
        let mut ledger = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
            .await
            .unwrap();
        assert_eq!(
            ledger.resume_plan(&Phase::Idle).await.unwrap(),
            vec![(
                dedup.clone(),
                Resume::Replay {
                    run: "run-1".into()
                }
            )]
        );
        assert_eq!(
            ledger.replay(&dedup, "run-1", "run-1", &Phase::Idle).await,
            Err(WakeError::WrongState),
            "a replay needs a fresh run id"
        );
        assert_eq!(
            ledger
                .replay(
                    &dedup,
                    "run-1",
                    "run-2",
                    &Phase::InFlight {
                        run: "active".into()
                    }
                )
                .await,
            Err(WakeError::WrongState),
        );
        ledger
            .replay(&dedup, "run-1", "run-2", &Phase::Idle)
            .await
            .unwrap();
        ledger
            .complete(&dedup, "run-2", &Phase::Idle)
            .await
            .unwrap();
        assert_eq!(ledger.entry(&dedup).unwrap().state, EntryState::Done);
        assert!(matches!(
            ledger
                .accept(&grant, event("d", json!(null)))
                .await
                .unwrap(),
            Admission::Duplicate {
                state: EntryState::Done,
                ..
            }
        ));
    });
}

#[test]
fn an_accepted_wake_waits_while_another_run_holds_the_conversation() {
    block_on(async {
        let store = Mem::default();
        let grant = grant_for(&store, key()).await;
        let mut ledger = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
            .await
            .unwrap();
        let wake = event("d", json!(null));
        let dedup = wake.dedup().to_string();
        ledger.accept(&grant, wake).await.unwrap();
        assert_eq!(
            ledger
                .resume_plan(&Phase::InFlight {
                    run: "other".into()
                })
                .await
                .unwrap(),
            vec![(
                dedup,
                Resume::Blocked(Block::Busy {
                    run: "other".into()
                })
            )]
        );
    });
}

#[test]
fn a_ledger_refuses_a_foreign_record_under_its_key() {
    block_on(async {
        let store = Mem::default();
        // A run-recovery-shaped record under the same key.
        let foreign = json!({
            "format": 1, "key": key(), "revision": 1,
            "phase": {"state": "idle"}, "snapshot": {}
        });
        store
            .compare_and_swap(&key(), None, 1, &serde_json::to_vec(&foreign).unwrap())
            .await
            .unwrap();
        assert!(matches!(
            WakeLedger::open(&store, key(), &AUTHORITY_CLOCK).await,
            Err(WakeError::InvalidRecord)
        ));
        let other = RecoveryKey {
            conversation: "other".into(),
            ..key()
        };
        let newer = json!({"format": 99});
        store
            .compare_and_swap(&other, None, 1, &serde_json::to_vec(&newer).unwrap())
            .await
            .unwrap();
        assert!(matches!(
            WakeLedger::open(&store, other, &AUTHORITY_CLOCK).await,
            Err(WakeError::UnsupportedFormat(99))
        ));
    });
}

#[test]
fn a_full_ledger_evicts_only_done_entries() {
    block_on(async {
        let store = Mem::default();
        let grant = grant_for(&store, key()).await;
        let mut ledger = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
            .await
            .unwrap();
        let mut first = String::new();
        for i in 0..MAX_ENTRIES {
            let wake = event(&format!("d{i}"), json!(null));
            if i == 0 {
                first = wake.dedup().to_string();
            }
            ledger.accept(&grant, wake).await.unwrap();
        }
        assert_eq!(
            ledger.accept(&grant, event("overflow", json!(null))).await,
            Err(WakeError::Full),
            "nothing pending is ever dropped"
        );
        ledger
            .dispatch(&first, "run-1", Replay::Never)
            .await
            .unwrap();
        ledger
            .reconcile(&first, "run-1", Verdict::Applied)
            .await
            .unwrap();
        assert!(matches!(
            ledger
                .accept(&grant, event("overflow", json!(null)))
                .await
                .unwrap(),
            Admission::New { .. }
        ));
        assert!(ledger.entry(&first).is_none(), "the done entry was evicted");
    });
}

#[test]
fn dispatched_replay_cannot_preempt_an_in_flight_conversation() {
    block_on(async {
        let store = Mem::default();
        let grant = grant_for(&store, key()).await;
        let mut ledger = WakeLedger::open(&store, key(), &AUTHORITY_CLOCK)
            .await
            .unwrap();
        let pending = event("read-only-replay", json!(null));
        let id = pending.dedup().to_owned();
        ledger.accept(&grant, pending).await.unwrap();
        ledger
            .dispatch(&id, "reader", Replay::Idempotent)
            .await
            .unwrap();
        assert_eq!(
            ledger
                .resume_plan(&Phase::InFlight {
                    run: "current".into()
                })
                .await
                .unwrap(),
            vec![(
                id,
                Resume::Blocked(Block::Busy {
                    run: "current".into()
                })
            )]
        );
    });
}

#[test]
fn a_note_declaration_is_not_an_idempotency_contract() {
    assert_eq!(
        Replay::from_declarations(&[Declaration::notes("journal")]),
        Replay::Never
    );
}

#[test]
fn off_is_read_only_on_first_open_and_restart_and_revocation_is_authoritative() {
    block_on(async {
        let store = Mem::default();
        let other_store = Mem::default();
        let external = grant_for(&other_store, key()).await;
        let clock = FakeClock(Cell::new(1_000.0));
        for _ in 0..2 {
            let mut off = WakeLedger::open(&store, key(), &clock).await.unwrap();
            assert!(off.resume_plan(&Phase::Idle).await.unwrap().is_empty());
            assert_eq!(
                off.accept(&external, event("off", json!(null))).await,
                Err(WakeError::Disabled)
            );
            assert_eq!(
                off.dispatch("unknown", "run", Replay::Never).await,
                Err(WakeError::Disabled)
            );
            off.disable().await.unwrap();
        }
        assert_eq!(store.writes.get(), 0);

        let mut owner = WakeOwner::open(&store, key(), &clock).await.unwrap();
        assert_eq!(
            owner.enable(0, 1).await,
            Err(WakeError::Invalid(Invalid::Grant))
        );
        let old = owner.enable(100, 4).await.unwrap();
        let mut stale = WakeLedger::open(&store, key(), &clock).await.unwrap();
        let queued = event("queued", json!({"pending":true}));
        let sent = event("sent", json!({"opaque":"receipt"}));
        stale.accept(&old, queued.clone()).await.unwrap();
        stale.accept(&old, sent.clone()).await.unwrap();
        stale
            .dispatch(sent.dedup(), "attempt", Replay::Idempotent)
            .await
            .unwrap();
        owner.disable().await.unwrap();

        assert_eq!(
            stale.dispatch(queued.dedup(), "late", Replay::Never).await,
            Err(WakeError::Disabled)
        );
        assert_eq!(
            stale
                .replay(sent.dedup(), "attempt", "late", &Phase::Idle)
                .await,
            Err(WakeError::Disabled)
        );
        assert_eq!(
            stale.entry(queued.dedup()).unwrap().state,
            EntryState::Cancelled
        );
        assert!(stale.entry(queued.dedup()).unwrap().payload.is_none());
        assert_eq!(
            stale.resume_plan(&Phase::Idle).await.unwrap(),
            vec![(
                sent.dedup().into(),
                Resume::Blocked(Block::UnknownEffect {
                    run: "attempt".into()
                })
            )]
        );

        let mut owner = WakeOwner::open(&store, key(), &clock).await.unwrap();
        assert_eq!(owner.current_grant().await, Err(WakeError::Disabled));
        let new = owner.enable(100, 1).await.unwrap();
        assert_ne!(old, new);
        assert_eq!(
            stale.accept(&old, event("late", json!(null))).await,
            Err(WakeError::StaleGrant)
        );
        assert_eq!(
            stale
                .replay(sent.dedup(), "attempt", "late", &Phase::Idle)
                .await,
            Err(WakeError::StaleGrant)
        );
        assert!(matches!(
            stale.accept(&new, queued.clone()).await.unwrap(),
            Admission::Duplicate {
                state: EntryState::Cancelled,
                ..
            }
        ));
        stale
            .reconcile(sent.dedup(), "attempt", Verdict::NoEffect)
            .await
            .unwrap();
        assert_eq!(
            stale.entry(sent.dedup()).unwrap().state,
            EntryState::Cancelled
        );
        let fresh = event("fresh", json!(null));
        stale.accept(&new, fresh.clone()).await.unwrap();
        let permit = stale
            .dispatch(fresh.dedup(), "only", Replay::Idempotent)
            .await
            .unwrap();
        assert_eq!(permit.deadline_ms(), 1_100);
        assert_eq!(
            stale
                .replay(fresh.dedup(), "only", "second", &Phase::Idle)
                .await,
            Err(WakeError::Disabled)
        );
        assert_eq!(owner.current_grant().await, Err(WakeError::Disabled));
    });
}

#[test]
fn expiry_is_checked_at_dispatch_and_after_restart_without_extending_authority() {
    block_on(async {
        let store = Mem::default();
        let clock = FakeClock(Cell::new(1_000.0));
        let mut owner = WakeOwner::open(&store, key(), &clock).await.unwrap();
        let old = owner.enable(50, 2).await.unwrap();
        let work = event("over-deadline", json!(null));
        let mut ledger = WakeLedger::open(&store, key(), &clock).await.unwrap();
        ledger.accept(&old, work.clone()).await.unwrap();
        clock.0.set(1_050.0);
        let mut ledger = WakeLedger::open(&store, key(), &clock).await.unwrap();
        assert!(ledger.resume_plan(&Phase::Idle).await.unwrap().is_empty());
        assert_eq!(
            ledger.entry(work.dedup()).unwrap().state,
            EntryState::Cancelled
        );
        // Once observed at the deadline, a clock rollback cannot restore the grant.
        clock.0.set(1_001.0);
        assert_eq!(
            ledger.dispatch(work.dedup(), "late", Replay::Never).await,
            Err(WakeError::Disabled)
        );
        assert_eq!(
            ledger.accept(&old, event("late", json!(null))).await,
            Err(WakeError::Disabled)
        );
        let new = owner.enable(10, 1).await.unwrap();
        assert!(matches!(
            ledger.accept(&new, work.clone()).await.unwrap(),
            Admission::Duplicate {
                state: EntryState::Cancelled,
                ..
            }
        ));
        assert_eq!(
            ledger.accept(&old, event("late", json!(null))).await,
            Err(WakeError::StaleGrant)
        );
    });
}
