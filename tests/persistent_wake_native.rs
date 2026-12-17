#![cfg(all(unix, feature = "harness-recovery"))]

use async_trait::async_trait;
use serde_json::json;
use std::{
    cell::Cell,
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
};
use this::durable_harness::FileRecoveryStore;
use this_harness::{
    Cancel, Declaration, Delta, Failure, Finish, Harness, Limits, Outcome, Reply, Request, Stop,
    ToolCall, ToolSpec, Toolbox, Transport,
    durable::{Phase, Recovery, RecoveryKey, RecoveryStore},
    persistent_wake::{
        Admission, Block, EntryState, HostEvent, MAX_GRANT_MS, MAX_GRANT_RUNS, Replay, Resume,
        Verdict, Wake, WakeError, WakeLedger, WakeOwner,
    },
};

fn key(conversation: &str) -> RecoveryKey {
    RecoveryKey {
        principal: "fixture-owner".into(),
        scope: "fixture-workspace".into(),
        conversation: conversation.into(),
    }
}

fn event(id: &str) -> Wake {
    HostEvent {
        source: "fixture-host".into(),
        kind: "virtual-run".into(),
        id: id.into(),
        payload: json!({"reference":"inert-only"}),
    }
    .normalize()
    .unwrap()
}

struct Script(Cell<bool>);
#[async_trait(?Send)]
impl Transport for Script {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        let first = !self.0.replace(true);
        Ok(Reply {
            text: if first { "".into() } else { "Done.".into() },
            calls: if first {
                vec![ToolCall {
                    id: "fixture-call".into(),
                    name: "marker".into(),
                    arguments: json!({}),
                }]
            } else {
                vec![]
            },
            finish: if first { Finish::Tools } else { Finish::Stop },
            served: None,
            usage: None,
        })
    }
}

/// A real, ephemeral, host-bound native effect; no unrelated files or network.
struct VirtualWrite(PathBuf);
#[async_trait(?Send)]
impl Toolbox for VirtualWrite {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "marker".into(),
            description: "Create the inert trial receipt".into(),
            parameters: json!({"type":"object"}),
            parallel_safe: false,
        }]
    }
    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::writes("marker")]
    }
    async fn call(&self, _: &ToolCall) -> Outcome {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.0.join("fixture-effect"))
            .unwrap();
        file.write_all(b"measured-fixture-effect").unwrap();
        file.sync_all().unwrap();
        File::open(&self.0).unwrap().sync_all().unwrap();
        Outcome::ok("inert effect confirmed")
    }
}

struct FixedClock;
static AUTHORITY_CLOCK: FixedClock = FixedClock;
impl this_harness::Clock for FixedClock {
    fn now_ms(&self) -> f64 {
        1000.0
    }
    fn sleep(&self, _: u64) -> Option<this_harness::Sleep> {
        None
    }
}

async fn grant_for<S: this_harness::durable::RecoveryStore>(
    store: &S,
    key: RecoveryKey,
) -> this_harness::persistent_wake::WakeGrant
where
    S::Error: std::fmt::Debug,
{
    let mut owner = WakeOwner::open(store, key, &AUTHORITY_CLOCK).await.unwrap();
    match owner.current_grant().await {
        Ok(grant) => grant,
        Err(WakeError::Disabled) => owner.enable(MAX_GRANT_MS, MAX_GRANT_RUNS).await.unwrap(),
        Err(other) => panic!("fixture authority: {other:?}"),
    }
}

#[tokio::test]
async fn persistent_wake_native_child() {
    let Some(dir) = std::env::var_os("THIS_PERSISTENT_WAKE_NATIVE_FIXTURE").map(PathBuf::from)
    else {
        return;
    };
    let store = FileRecoveryStore::open(&dir).unwrap();
    let grant = grant_for(&store, key("wake:trial")).await;
    let mut ledger = WakeLedger::open(&store, key("wake:trial"), &AUTHORITY_CLOCK)
        .await
        .unwrap();

    let canceled = event("canceled-before-dispatch");
    let canceled_id = canceled.dedup().to_owned();
    assert!(matches!(
        ledger.accept(&grant, canceled).await.unwrap(),
        Admission::New { .. }
    ));
    ledger.cancel_pending(&canceled_id).await.unwrap();

    let wake = event("write-once");
    let id = wake.dedup().to_owned();
    assert!(matches!(
        ledger.accept(&grant, wake).await.unwrap(),
        Admission::New { .. }
    ));
    let tool = Rc::new(VirtualWrite(dir));
    let replay = Replay::from_declarations(&tool.declarations());
    assert_eq!(replay, Replay::Never);
    ledger.dispatch(&id, "trial", replay).await.unwrap();
    assert!(matches!(
        ledger.cancel_pending(&id).await,
        Err(WakeError::WrongState)
    ));

    let harness = Harness::new(
        "fixture",
        Limits::default(),
        Rc::new(Script(Cell::new(false))),
        tool,
        |_| {},
    );
    let mut recovery = Recovery::initialize(&store, key("trial"), &harness)
        .await
        .unwrap();
    harness.handle().enqueue("Run inert trial");
    recovery.save_queue(&harness).await.unwrap();
    recovery.admit("trial".into(), &harness).await.unwrap();
    recovery.arm_receipts(&harness).unwrap();
    assert_eq!(harness.resume().await, Some(Stop::Done));
    let receipt = recovery.take_receipt(&harness).unwrap();
    recovery.finish_clean(&harness, &receipt).await.unwrap();
    // Exit after the native run becomes Idle yet before the separate wake acknowledgement.
    std::process::exit(89);
}

fn persist_in_other_process(dir: &Path) {
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "persistent_wake_native_child", "--nocapture"])
        .env("THIS_PERSISTENT_WAKE_NATIVE_FIXTURE", dir)
        .output()
        .unwrap();
    assert_eq!(
        child.status.code(),
        Some(89),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
}

#[tokio::test]
async fn persistent_wake_native_reopens_and_never_reissues_an_unreconciled_write() {
    let tmp = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    persist_in_other_process(tmp.path());
    let store = FileRecoveryStore::open(tmp.path()).unwrap();
    let ledger_key = key("wake:trial");
    let mut owner = WakeOwner::open(&store, ledger_key.clone(), &AUTHORITY_CLOCK)
        .await
        .unwrap();
    let grant = owner.current_grant().await.unwrap();
    let mut ledger = WakeLedger::open(&store, ledger_key.clone(), &AUTHORITY_CLOCK)
        .await
        .unwrap();
    let recovery = Recovery::open(&store, &key("trial")).await.unwrap();
    assert_eq!(recovery.phase(), &Phase::Idle);
    let canceled = event("canceled-before-dispatch");
    let canceled_id = canceled.dedup().to_owned();
    assert!(matches!(
        ledger.accept(&grant, canceled).await.unwrap(),
        Admission::Duplicate {
            state: EntryState::Cancelled,
            ..
        }
    ));
    assert!(ledger.entry(&canceled_id).unwrap().payload.is_none());
    assert!(matches!(
        ledger.dispatch(&canceled_id, "no-run", Replay::Never).await,
        Err(WakeError::WrongState)
    ));
    let revision = ledger.revision();
    ledger.cancel_pending(&canceled_id).await.unwrap(); // retry does not write
    assert_eq!(revision, ledger.revision());

    let work = event("write-once");
    let id = work.dedup().to_owned();
    assert!(matches!(
        ledger.accept(&grant, work.clone()).await.unwrap(),
        Admission::Duplicate {
            state: EntryState::Dispatched {
                replay: Replay::Never,
                ..
            },
            ..
        }
    ));
    assert_eq!(
        ledger.resume_plan(&Phase::Idle).await.unwrap(),
        vec![(
            id.clone(),
            Resume::Blocked(Block::UnknownEffect {
                run: "trial".into()
            })
        )]
    );
    assert!(matches!(
        ledger.replay(&id, "trial", "repeat", &Phase::Idle).await,
        Err(WakeError::WrongState)
    ));
    assert_eq!(
        fs::read(tmp.path().join("fixture-effect")).unwrap(),
        b"measured-fixture-effect"
    );
    ledger
        .reconcile(&id, "trial", Verdict::Applied)
        .await
        .unwrap(); // host measured exact external receipt
    assert!(matches!(
        ledger.accept(&grant, work).await.unwrap(),
        Admission::Duplicate {
            state: EntryState::Done,
            ..
        }
    ));
    assert!(ledger.entry(&id).unwrap().payload.is_none());

    let bytes = store.load(&ledger_key).await.unwrap().unwrap();
    for foreign in [
        RecoveryKey {
            principal: "other-owner".into(),
            ..ledger_key.clone()
        },
        RecoveryKey {
            scope: "other-workspace".into(),
            ..ledger_key.clone()
        },
    ] {
        assert!(store.load(&foreign).await.unwrap().is_none());
        assert!(
            store
                .compare_and_swap(&foreign, None, 1, &bytes)
                .await
                .is_err()
        );
        let target = WakeLedger::open(&store, foreign, &AUTHORITY_CLOCK)
            .await
            .unwrap();
        assert!(target.entry(&id).is_none());
    }
}

#[tokio::test]
async fn persistent_wake_native_owner_revocation_is_durable_and_off_open_does_not_store() {
    let dir = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let scope = key("wake:owner-authority");
    let store = FileRecoveryStore::open(dir.path()).unwrap();
    let mut worker = WakeLedger::open(&store, scope.clone(), &AUTHORITY_CLOCK)
        .await
        .unwrap();
    assert!(matches!(
        worker.dispatch("absent", "run", Replay::Never).await,
        Err(WakeError::Disabled)
    ));
    assert!(store.load(&scope).await.unwrap().is_none());

    let mut owner = WakeOwner::open(&store, scope.clone(), &AUTHORITY_CLOCK)
        .await
        .unwrap();
    let old = owner.enable(10, 2).await.unwrap();
    let pending = event("queued");
    let handed = event("handed");
    worker.accept(&old, pending.clone()).await.unwrap();
    worker.accept(&old, handed.clone()).await.unwrap();
    worker
        .dispatch(handed.dedup(), "existing", Replay::Idempotent)
        .await
        .unwrap();
    owner.disable().await.unwrap();
    drop((owner, worker));
    drop(store);

    let store = FileRecoveryStore::open(dir.path()).unwrap();
    let mut owner = WakeOwner::open(&store, scope.clone(), &AUTHORITY_CLOCK)
        .await
        .unwrap();
    assert!(matches!(
        owner.current_grant().await,
        Err(WakeError::Disabled)
    ));
    let mut worker = WakeLedger::open(&store, scope, &AUTHORITY_CLOCK)
        .await
        .unwrap();
    assert_eq!(
        worker.entry(pending.dedup()).unwrap().state,
        EntryState::Cancelled
    );
    assert_eq!(
        worker.resume_plan(&Phase::Idle).await.unwrap(),
        vec![(
            handed.dedup().into(),
            Resume::Blocked(Block::UnknownEffect {
                run: "existing".into()
            })
        )]
    );
    let new = owner.enable(10, 2).await.unwrap();
    assert!(matches!(
        worker.accept(&old, event("straggler")).await,
        Err(WakeError::StaleGrant)
    ));
    assert!(matches!(
        worker
            .replay(handed.dedup(), "existing", "new", &Phase::Idle)
            .await,
        Err(WakeError::StaleGrant)
    ));
    assert!(matches!(
        worker.accept(&new, pending).await.unwrap(),
        Admission::Duplicate {
            state: EntryState::Cancelled,
            ..
        }
    ));
}
