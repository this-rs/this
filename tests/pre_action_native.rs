#![cfg(all(unix, feature = "harness-recovery"))]

use async_trait::async_trait;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use this::durable_harness::FileRecoveryStore;
use this_harness::{
    Cancel, Clock, ConversationIdentity, Delta, Failure, Finish, Harness, Limits, Reply, Request,
    Sleep, Stop, ToolCall, Toolbox, Transport,
    durable::{Phase, Recovery, RecoveryKey, RecoveryStore},
    persistent_wake::{
        Admission, EntryState, HostEvent, Replay, Wake, WakeError, WakeGrant, WakeLedger, WakeOwner,
    },
    pre_action::{
        Error, Experience, ExperienceScope, Forecast, Journal, Observation, Refusal, Run, Simulator,
    },
};
use this_inert_generator::{
    Job, Spec,
    harness::{PortSimulator, PortTrialTool},
};

fn identity() -> ConversationIdentity {
    ConversationIdentity {
        entity: "local-agent".into(),
        scope: "inert-workspace".into(),
        conversation: "simulated-room".into(),
        session: "fixture".into(),
    }
}

fn scope(who: &ConversationIdentity) -> ExperienceScope {
    ExperienceScope::from_authenticated_host(who, "virtual-port-fixture", "measured-experience")
        .unwrap()
}

fn key(id: &ConversationIdentity, conversation: &str) -> RecoveryKey {
    RecoveryKey {
        principal: id.entity.clone(),
        scope: id.scope.clone(),
        conversation: conversation.into(),
    }
}

#[derive(Default)]
struct FixtureClock(Cell<Option<f64>>);

impl Clock for FixtureClock {
    fn now_ms(&self) -> f64 {
        self.0.get().unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs_f64()
                * 1000.0
        })
    }
    fn sleep(&self, ms: u64) -> Option<Sleep> {
        Some(Box::pin(tokio::time::sleep(Duration::from_millis(ms))))
    }
}

fn wake_key(who: &ConversationIdentity) -> RecoveryKey {
    key(who, &format!("wake:{}", who.conversation))
}

fn wake(n: usize) -> Wake {
    HostEvent {
        source: "fixture-host".into(),
        kind: "port-trial".into(),
        id: format!("trial-{n}"),
        payload: Value::Null,
    }
    .normalize()
    .unwrap()
}

fn fixture(n: usize) -> Spec {
    let n2 = n == 2;
    let job = |id: &str, duration, reward| Job {
        id: id.into(),
        port: "port".into(),
        arrival: 0,
        duration,
        reward,
    };
    Spec {
        revision: 4,
        capacities: [("port".into(), 1)].into(),
        jobs: match n {
            0 => vec![job("synthetic-a", 2, 4), job("synthetic-b", 2, 9)],
            1 => vec![
                job("synthetic-c", 2, 8),
                job("synthetic-d", 1, 9),
                job("synthetic-e", 1, 4),
            ],
            _ => vec![],
        },
        horizon: if n2 { 1 } else { 3 },
    }
}

struct Script {
    number: usize,
    spoke: Cell<bool>,
}
#[async_trait(?Send)]
impl Transport for Script {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        let first = !self.spoke.replace(true);
        Ok(Reply {
            text: if first { String::new() } else { "Done.".into() },
            calls: if first {
                vec![ToolCall {
                    id: format!("tool-{}", self.number),
                    name: "run_inert_trial".into(),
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

async fn resume_before_deadline(
    harness: &Harness,
    clock: &dyn Clock,
    deadline_ms: u64,
) -> Result<Option<Stop>, &'static str> {
    let remaining = deadline_ms
        .checked_sub(clock.now_ms() as u64)
        .filter(|ms| *ms > 0)
        .ok_or("host refuses late runner")?;
    harness
        .handle()
        .set_run_bounds(Limits::default().max_tours, Some(remaining));
    tokio::time::timeout(Duration::from_millis(remaining), harness.resume())
        .await
        .map_err(|_| "host stopped expired runner")
}

async fn one_trial(
    store: &Rc<FileRecoveryStore>,
    who: &ConversationIdentity,
    n: usize,
    clock: Rc<FixtureClock>,
    grant: &WakeGrant,
) -> Run {
    let mut ledger = WakeLedger::open(store.as_ref(), wake_key(who), clock.as_ref())
        .await
        .unwrap();
    let w = wake(n);
    let id = w.dedup().to_owned();
    assert!(matches!(
        ledger.accept(grant, w).await.unwrap(),
        Admission::New { .. }
    ));
    let run = format!("run-{n}");
    let replay = Replay::from_declarations(&[this_harness::Declaration::writes("run_inert_trial")]);
    assert_eq!(replay, Replay::Never);
    let permit = ledger.dispatch(&id, &run, replay).await.unwrap();
    let deadline = permit.deadline_ms();
    let limit = permit.remaining_ms(clock.as_ref()).unwrap();
    let tool = Rc::new(
        PortTrialTool::from_host(store.clone(), scope(who), permit, clock.clone(), fixture(n))
            .unwrap(),
    );
    assert_eq!(replay, Replay::from_declarations(&tool.declarations()));
    let harness = Harness::new(
        "fixture",
        Limits {
            budget_ms: Some(limit),
            ..Limits::default()
        },
        Rc::new(Script {
            number: n,
            spoke: Cell::new(false),
        }),
        tool.clone(),
        |_| {},
    )
    .with_clock(clock.clone());
    let run_key = key(who, "simulated-room");
    let mut recovery = if n == 0 {
        Recovery::initialize(store.as_ref(), run_key, &harness)
            .await
            .unwrap()
    } else {
        Recovery::open(store.as_ref(), &run_key).await.unwrap()
    };
    recovery.restore(&harness).unwrap();
    harness.handle().enqueue("Run host-bound virtual trial");
    recovery.save_queue(&harness).await.unwrap();
    recovery.admit(run.clone(), &harness).await.unwrap();
    recovery.arm_receipts(&harness).unwrap();
    let stopped = resume_before_deadline(&harness, clock.as_ref(), deadline)
        .await
        .unwrap();
    if n < 2 {
        assert_eq!(stopped, Some(Stop::Done));
    } else {
        assert_eq!(stopped, Some(Stop::Refused("inert_trial_no_action".into())));
    }
    let observed = tool
        .take_result()
        .expect("Harness actually called the bound tool");
    assert_eq!(tool.applied(), usize::from(n < 2));
    if n < 2 {
        let receipt = recovery.take_receipt(&harness).unwrap();
        recovery.finish_clean(&harness, &receipt).await.unwrap();
        ledger.complete(&id, &run, recovery.phase()).await.unwrap();
    } else {
        // A Write tool's refusal is not automatically a proof of no effect to
        // Recovery, even though this fixture locally confirms zero mutations.
        let receipt = recovery.take_receipt(&harness).unwrap();
        assert!(matches!(
            recovery.finish_clean(&harness, &receipt).await,
            Err(this_harness::durable::RecoveryError::UnconfirmedEffects)
        ));
        assert!(matches!(recovery.phase(), Phase::InFlight { .. }));
    }
    observed
}

fn temp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}

#[tokio::test]
async fn pre_action_child() {
    let Some(dir) = std::env::var_os("THIS_PRE_ACTION_CHILD_DIR").map(PathBuf::from) else {
        return;
    };
    let store = Rc::new(FileRecoveryStore::open(&dir).unwrap());
    let owner = identity();
    let clock = Rc::new(FixtureClock::default());
    let mut admin = WakeOwner::open(store.as_ref(), wake_key(&owner), clock.as_ref())
        .await
        .unwrap();
    let grant = admin.enable(30_000, 4).await.unwrap();
    for n in 0..3 {
        let result = one_trial(&store, &owner, n, clock.clone(), &grant).await;
        if n < 2 {
            let Run::Lived(receipt) = result else {
                panic!("no measured receipt")
            };
            assert!(receipt.eligible_evidence());
        } else {
            assert_eq!(result, Run::Rejected(Refusal::NoAction));
        }
    }
    std::process::exit(89);
}

fn cross_process(dir: &Path) {
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "pre_action_child", "--nocapture"])
        .env("THIS_PRE_ACTION_CHILD_DIR", dir)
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
async fn harness_measures_virtual_action_and_reopens_only_lived_experience() {
    let temp = temp();
    cross_process(temp.path());
    let store = FileRecoveryStore::open(temp.path()).unwrap();
    let who = identity();
    let host_scope = scope(&who);
    let journal = Journal::from_host(&store, &host_scope);
    let clock = FixtureClock::default();
    let mut admin = WakeOwner::open(&store, wake_key(&who), &clock)
        .await
        .unwrap();
    let grant = admin.current_grant().await.unwrap();
    let mut reopened = WakeLedger::open(&store, wake_key(&who), &clock)
        .await
        .unwrap();
    let mut foreign_scope = who.clone();
    foreign_scope.scope = "other-workspace".into();
    let mut foreign_owner = who.clone();
    foreign_owner.entity = "other-agent".into();
    for n in 0..3 {
        let delivered = reopened.accept(&grant, wake(n)).await.unwrap();
        if n < 2 {
            assert!(matches!(
                delivered,
                Admission::Duplicate {
                    state: EntryState::Done,
                    ..
                }
            ));
        } else {
            assert!(matches!(
                delivered,
                Admission::Duplicate {
                    state: EntryState::Dispatched {
                        replay: Replay::Never,
                        ..
                    },
                    ..
                }
            ));
        }
        let w = wake(n);
        let id = w.dedup();
        let data = journal.recalled(id).await.unwrap();
        if n < 2 {
            let e = data.unwrap();
            assert!(e.eligible_evidence());
            assert_eq!(e.predicted.measure, e.observed.measure);
            assert_eq!(e.observed.measure.utility, if n == 0 { 9 } else { 17 });
            assert_eq!(e.observed.measure.completed, if n == 0 { 1 } else { 2 });
            let mut adapter = PortSimulator::new(4);
            assert!(matches!(
                journal.run(id, &mut adapter, &fixture(n)).await,
                Err(Error::AlreadyAttempted)
            ));
            assert_eq!(adapter.applied(), 0);
            let serialized = serde_json::to_string(&e).unwrap();
            assert!(!serialized.contains("synthetic-"));
        } else {
            assert!(data.is_none());
        }
        for outsider in [&foreign_scope, &foreign_owner] {
            assert!(
                Journal::from_host(&store, &scope(outsider))
                    .recalled(id)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        for (project, purpose) in [
            ("other-project", "measured-experience"),
            ("virtual-port-fixture", "other-purpose"),
        ] {
            let outsider =
                ExperienceScope::from_authenticated_host(&who, project, purpose).unwrap();
            assert!(
                Journal::from_host(&store, &outsider)
                    .recalled(id)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
    }
    assert_eq!(
        Recovery::open(&store, &key(&who, "simulated-room"))
            .await
            .unwrap()
            .phase(),
        &Phase::InFlight {
            run: "run-2".into()
        }
    );
}

struct Unconfirmed {
    touched: bool,
}
impl Simulator for Unconfirmed {
    type Scenario = ();
    type Action = ();
    fn simulate(&self, _: &()) -> Result<((), Forecast), Refusal> {
        let adapter = PortSimulator::new(4);
        let (_, f) = adapter.simulate(&fixture(0))?;
        Ok(((), f))
    }
    fn apply_and_observe(&mut self, _: ()) -> Option<Observation> {
        self.touched = true;
        None
    }
}
#[tokio::test]
async fn ambiguous_effect_is_reserved_but_never_lived_or_replayed() {
    let temp = temp();
    let store = FileRecoveryStore::open(temp.path()).unwrap();
    let who = identity();
    let event = wake(0);
    let id = event.dedup();
    let host_scope = scope(&who);
    let journal = Journal::from_host(&store, &host_scope);
    let mut engine = Unconfirmed { touched: false };
    assert!(matches!(
        journal.run(id, &mut engine, &()).await,
        Err(Error::EffectUnknown)
    ));
    assert!(engine.touched);
    let reopened = FileRecoveryStore::open(temp.path()).unwrap();
    let journal = Journal::from_host(&reopened, &host_scope);
    assert!(matches!(
        journal.recalled(id).await,
        Err(Error::EffectUnknown)
    ));
    let mut no_retry = Unconfirmed { touched: false };
    assert!(matches!(
        journal.run(id, &mut no_retry, &()).await,
        Err(Error::AlreadyAttempted)
    ));
    assert!(!no_retry.touched);
}

// Fixture-only Obrain projection adapter. The already-authenticated host owns
// the directory and resolves an independent database for each principal/workspace.
// SQL/GQL is fixed; the model never supplies a path, query, principal or workspace.
struct LocalObrain<'a> {
    bin: &'a Path,
    base: &'a Path,
    scope: String,
}

impl<'a> LocalObrain<'a> {
    fn for_host(bin: &'a Path, base: &'a Path, who: &ConversationIdentity) -> Self {
        Self::for_scope(bin, base, &scope(who))
    }
    fn for_scope(bin: &'a Path, base: &'a Path, scope: &ExperienceScope) -> Self {
        Self {
            bin,
            base,
            scope: scope.fingerprint(),
        }
    }
    fn path(&self) -> PathBuf {
        self.base.join(format!("{}.obrain", self.scope))
    }

    fn query(&self, query: &str, params: &[String]) -> Value {
        let mut cmd = Command::new(self.bin);
        cmd.arg("query")
            .arg(self.path())
            .arg(query)
            .args(["--format", "json"]);
        for p in params {
            cmd.arg("-p").arg(p);
        }
        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn project(&self, wake: &str, experience: &Experience) {
        if !self.path().exists() {
            let init = Command::new(self.bin)
                .arg("init")
                .arg(self.path())
                .output()
                .unwrap();
            assert!(
                init.status.success(),
                "{}",
                String::from_utf8_lossy(&init.stderr)
            );
        }
        let payload = serde_json::to_string(experience).unwrap();
        let scoped = serde_json::to_string(&self.scope).unwrap();
        let ident = serde_json::to_string(wake).unwrap();
        let arg = serde_json::to_string(&payload).unwrap();
        // Projection only from authenticated, already-lived POSIX receipt.
        let rows=self.query(
            "MERGE (r:PreActionExperience {scope: $scope, wake: $wake}) SET r.receipt = $receipt, r.eligible = $eligible RETURN r.wake",
            &[format!("scope={scoped}"),format!("wake={ident}"),format!("receipt={arg}"),format!("eligible={}",experience.eligible_evidence())],
        );
        assert_eq!(rows.as_array().unwrap().len(), 1);
    }

    fn recall(&self, wake: &str) -> Option<Experience> {
        if !self.path().exists() {
            return None;
        }
        let rows = self.query(
            "MATCH (r:PreActionExperience {scope: $scope, wake: $wake}) RETURN r.receipt",
            &[
                format!("scope={}", serde_json::to_string(&self.scope).unwrap()),
                format!("wake={}", serde_json::to_string(wake).unwrap()),
            ],
        );
        let rows = rows.as_array().unwrap();
        assert!(rows.len() <= 1, "one wake must not create two memory rows");
        let text = rows.first()?["r.receipt"].as_str().unwrap();
        let record: String = serde_json::from_str(text).unwrap();
        Some(serde_json::from_str(&record).unwrap())
    }
}

#[tokio::test]
#[ignore = "opt-in: requires a local Obrain executable, never a service or user database"]
async fn lived_experience_projects_into_disposable_real_obrain() {
    let bin = std::env::var_os("THIS_PRE_ACTION_OBRAIN_BIN")
        .map(PathBuf::from)
        .expect("absolute local obrain path");
    assert!(bin.is_absolute());
    let temp = temp();
    cross_process(temp.path());
    let store = FileRecoveryStore::open(temp.path()).unwrap();
    let who = identity();
    let host_scope = scope(&who);
    let journal = Journal::from_host(&store, &host_scope);
    let projection = LocalObrain::for_host(&bin, temp.path(), &who);
    for n in 0..3 {
        let event = wake(n);
        let id = event.dedup();
        let from_native = journal.recalled(id).await.unwrap();
        if let Some(e) = &from_native {
            projection.project(id, e);
            projection.project(id, e); // retry indexing, not execution
        }
        // Every CLI read is a new process reopening the physical database.
        assert_eq!(
            LocalObrain::for_host(&bin, temp.path(), &who).recall(id),
            from_native
        );
        let mut other = who.clone();
        other.scope = "other-workspace".into();
        assert!(
            LocalObrain::for_host(&bin, temp.path(), &other)
                .recall(id)
                .is_none()
        );
        let mut other = who.clone();
        other.entity = "other-agent".into();
        assert!(
            LocalObrain::for_host(&bin, temp.path(), &other)
                .recall(id)
                .is_none()
        );

        let different_project =
            ExperienceScope::from_authenticated_host(&who, "other-project", "measured-experience")
                .unwrap();
        assert!(
            LocalObrain::for_scope(&bin, temp.path(), &different_project)
                .recall(id)
                .is_none()
        );
    }
    assert!(
        projection.path().is_dir(),
        "an actual Obrain database was created"
    );
}

#[tokio::test]
async fn host_binding_refuses_off_foreign_expired_and_model_supplied_authority() {
    let dir = temp();
    let store = Rc::new(FileRecoveryStore::open(dir.path()).unwrap());
    let owner = identity();
    let clock = Rc::new(FixtureClock(Cell::new(Some(1_000.0))));
    let event = wake(0);
    let id = event.dedup().to_owned();
    let ledger_key = wake_key(&owner);
    let mut ledger = WakeLedger::open(store.as_ref(), ledger_key.clone(), clock.as_ref())
        .await
        .unwrap();
    assert!(matches!(
        ledger.dispatch(&id, "off", Replay::Never).await,
        Err(WakeError::Disabled)
    ));
    assert!(store.load(&ledger_key).await.unwrap().is_none());
    let mut host = WakeOwner::open(store.as_ref(), ledger_key, clock.as_ref())
        .await
        .unwrap();
    let grant = host.enable(50, 3).await.unwrap();
    ledger.accept(&grant, event).await.unwrap();
    let permit = ledger
        .dispatch(&id, "correct", Replay::Never)
        .await
        .unwrap();
    let tool = PortTrialTool::from_host(
        store.clone(),
        scope(&owner),
        permit,
        clock.clone(),
        fixture(0),
    )
    .unwrap();

    let mut outsider = owner.clone();
    outsider.conversation = "someone-elses-room".into();
    let second = wake(1);
    let different = second.dedup().to_owned();
    ledger.accept(&grant, second).await.unwrap();
    let permit = ledger
        .dispatch(&different, "foreign", Replay::Never)
        .await
        .unwrap();
    assert!(
        PortTrialTool::from_host(
            store.clone(),
            scope(&outsider),
            permit,
            clock.clone(),
            fixture(1)
        )
        .is_none()
    );

    let mut call = ToolCall {
        id: "injected".into(),
        name: "run_inert_trial".into(),
        arguments: json!({"deadline_ms": 9_999, "owner": "local-agent", "enabled": true}),
    };
    assert_eq!(
        tool.call(&call).await.refused.as_deref(),
        Some("inert_trial_outside_host_binding")
    );
    call.arguments = json!({});
    clock.0.set(Some(1_050.0));
    assert_eq!(
        tool.call(&call).await.refused.as_deref(),
        Some("inert_trial_authority_expired")
    );
    assert_eq!(tool.applied(), 0);
    let host_scope = scope(&owner);
    assert!(
        Journal::from_host(store.as_ref(), &host_scope)
            .recalled(&id)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn expiry_at_the_reservation_boundary_stays_unconfirmed_without_virtual_effect() {
    let dir = temp();
    let store = FileRecoveryStore::open(dir.path()).unwrap();
    let who = identity();
    let scope = scope(&who);
    let journal = Journal::from_host(&store, &scope);
    let mut engine = PortSimulator::new(4);
    let checkpoints = Cell::new(0);
    let w = wake(0);
    let result = journal
        .run_guarded(w.dedup(), &mut engine, &fixture(0), || {
            let n = checkpoints.get();
            checkpoints.set(n + 1);
            n < 2 // permit expires after reservation, before the actual effect
        })
        .await;
    assert!(matches!(result, Err(Error::AuthorityExpired)));
    assert_eq!(engine.applied(), 0);
    assert!(matches!(
        journal.recalled(w.dedup()).await,
        Err(Error::EffectUnknown)
    ));
    assert!(matches!(
        journal.run(w.dedup(), &mut engine, &fixture(0)).await,
        Err(Error::AlreadyAttempted)
    ));
}

struct WaitingTransport(Cell<bool>);

#[async_trait(?Send)]
impl Transport for WaitingTransport {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        self.0.set(true);
        std::future::pending().await
    }
}

#[tokio::test]
async fn host_deadline_timeboxes_active_harness_without_clearing_durable_uncertainty() {
    let dir = temp();
    let store = Rc::new(FileRecoveryStore::open(dir.path()).unwrap());
    let owner = identity();
    // Disk setup can take longer than the grant on CI. Control the admission clock;
    // the host still timeboxes the active harness with its real Tokio timer.
    let clock = Rc::new(FixtureClock(Cell::new(Some(1_000.0))));
    let key_ = wake_key(&owner);
    let mut admin = WakeOwner::open(store.as_ref(), key_.clone(), clock.as_ref())
        .await
        .unwrap();
    let grant = admin.enable(500, 1).await.unwrap();
    let mut ledger = WakeLedger::open(store.as_ref(), key_, clock.as_ref())
        .await
        .unwrap();
    let w = wake(0);
    let id = w.dedup().to_owned();
    ledger.accept(&grant, w).await.unwrap();
    let permit = ledger.dispatch(&id, "slow", Replay::Never).await.unwrap();
    let deadline = permit.deadline_ms();
    let port = Rc::new(
        PortTrialTool::from_host(
            store.clone(),
            scope(&owner),
            permit,
            clock.clone(),
            fixture(0),
        )
        .unwrap(),
    );
    let waiting = Rc::new(WaitingTransport(Cell::new(false)));
    let harness = Harness::new(
        "fixture",
        Limits::default(),
        waiting.clone(),
        port.clone(),
        |_| {},
    )
    .with_clock(clock.clone());
    let run_key = key(&owner, &owner.conversation);
    let mut recovery = Recovery::initialize(store.as_ref(), run_key, &harness)
        .await
        .unwrap();
    harness.handle().enqueue("Host-bound slow virtual trial");
    recovery.save_queue(&harness).await.unwrap();
    recovery.admit("slow".into(), &harness).await.unwrap();
    recovery.arm_receipts(&harness).unwrap();

    clock.0.set(Some(deadline as f64));
    assert!(matches!(
        resume_before_deadline(&harness, clock.as_ref(), deadline).await,
        Err("host refuses late runner")
    ));
    assert!(!waiting.0.get(), "an expired runner must not start");
    clock.0.set(Some(1_000.0));

    let result = resume_before_deadline(&harness, clock.as_ref(), deadline).await;
    assert!(
        matches!(
            result,
            Err("host stopped expired runner") | Ok(Some(Stop::Budget))
        ),
        "{result:?}"
    );
    assert!(
        waiting.0.get(),
        "the harness must have started before timeboxing it"
    );
    assert_eq!(port.applied(), 0);
    assert_eq!(recovery.phase(), &Phase::InFlight { run: "slow".into() });
    assert!(matches!(
        ledger.entry(&id).unwrap().state,
        EntryState::Dispatched {
            replay: Replay::Never,
            ..
        }
    ));
}
