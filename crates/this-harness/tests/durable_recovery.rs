#![cfg(not(target_arch = "wasm32"))]

use std::{
    cell::RefCell,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{self, Command},
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::{Value, json};
use this_agent::{Stop, substrate::Grants};
use this_harness::{
    Cancel, Declaration, Delta, Failure, Finish, Harness, Limits, Outcome, Reply, Request,
    ToolCall, ToolSpec, Toolbox, Transport,
    durable::{MAX_RECOVERY_BYTES, Phase, Recovery, RecoveryError, RecoveryKey, RecoveryStore},
};

fn key() -> RecoveryKey {
    RecoveryKey {
        principal: "owner".into(),
        scope: "workspace".into(),
        conversation: "conversation".into(),
    }
}

/// A real filesystem witness, NOT the production store. create_new excludes
/// the other process during CAS; rename publishes one record. The test only
/// kills a worker AFTER CAS exits, so abandoned fixture locks are out of scope.
struct Store(PathBuf);

struct Lock(PathBuf);
impl Drop for Lock {
    fn drop(&mut self) {
        fs::remove_file(&self.0).unwrap();
    }
}

fn await_until(mut predicate: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(8);
    while !predicate() {
        assert!(Instant::now() < end, "fixture sync timeout");
        thread::sleep(Duration::from_millis(5));
    }
}

#[async_trait(?Send)]
impl RecoveryStore for Store {
    type Error = io::Error;

    async fn load(&self, _: &RecoveryKey) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.0.join("checkpoint")) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    async fn compare_and_swap(
        &self,
        key: &RecoveryKey,
        expected: Option<u64>,
        new_revision: u64,
        record: &[u8],
    ) -> io::Result<bool> {
        if self.0.join("fail-save").exists() {
            return Err(io::Error::other("injected storage failure"));
        }
        let lock = self.0.join("lock");
        await_until(
            || match OpenOptions::new().create_new(true).write(true).open(&lock) {
                Ok(_) => true,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => false,
                Err(e) => panic!("fixture lock: {e}"),
            },
        );
        let _lock = Lock(lock);
        let revision = self.load(key).await?.map(|bytes| {
            serde_json::from_slice::<Value>(&bytes).unwrap()["revision"]
                .as_u64()
                .unwrap()
        });
        if revision != expected {
            return Ok(false);
        }
        assert_eq!(
            serde_json::from_slice::<Value>(record).unwrap()["revision"],
            new_revision
        );
        let tmp = self.0.join("next");
        let mut file = File::create(&tmp)?;
        file.write_all(record)?;
        file.sync_all()?;
        fs::rename(tmp, self.0.join("checkpoint"))?;
        #[cfg(unix)]
        File::open(&self.0)?.sync_all()?;
        Ok(true)
    }
}

struct Temp(PathBuf);
impl Temp {
    fn make() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self::make_at(stamp)
    }

    fn make_at(stamp: u128) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        for _ in 0..32 {
            let seq = NEXT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("this-recovery-{}-{stamp}-{seq}", process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create recovery fixture: {err}"),
            }
        }
        panic!("no free recovery fixture directory")
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn same_clock_reading_allocates_distinct_live_fixtures() {
    // Deliberately keep both live; Drop must not remove the other test's data.
    let first = Temp::make_at(0);
    let second = Temp::make_at(0);
    assert_ne!(first.0, second.0);
    fs::write(second.0.join("sentinel"), b"still here").unwrap();
    drop(first);
    assert_eq!(fs::read(second.0.join("sentinel")).unwrap(), b"still here");
}

struct Engine(RefCell<bool>);
#[async_trait(?Send)]
impl Transport for Engine {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        let first = !self.0.replace(true);
        Ok(Reply {
            text: if first { "".into() } else { "Done.".into() },
            calls: if first {
                vec![ToolCall {
                    id: "local-1".into(),
                    name: "write_once".into(),
                    arguments: json!({}),
                }]
            } else {
                Vec::new()
            },
            finish: if first { Finish::Tools } else { Finish::Stop },
            served: None,
            usage: None,
        })
    }
}

type Active = Rc<RefCell<Option<(Rc<Harness>, Recovery<'static, Store>)>>>;

struct Tool {
    dir: PathBuf,
    crash: Option<Active>,
}

#[async_trait(?Send)]
impl Toolbox for Tool {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "write_once".into(),
            description: "Test effect".into(),
            parameters: json!({ "type": "object" }),
            parallel_safe: false,
        }]
    }

    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::writes("write_once")]
    }

    async fn call(&self, _: &ToolCall) -> Outcome {
        if let Some(active) = &self.crash {
            let (harness, mut recovery) = active.borrow_mut().take().unwrap();
            harness.handle().enqueue("held during tool");
            recovery.save_queue(&harness).await.unwrap();
        }
        let mut effect = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("external-effect"))
            .unwrap();
        writeln!(effect, "one write").unwrap();
        effect.sync_all().unwrap();
        if self.crash.is_some() {
            // No Rust destructors and no terminal step/receipt.
            process::exit(86);
        }
        Outcome::ok("written")
    }
}

fn harness(dir: &Path, crash: Option<Active>) -> Harness {
    Harness::new(
        "fixture",
        Limits::default(),
        Rc::new(Engine(RefCell::new(false))),
        Rc::new(Tool {
            dir: dir.into(),
            crash,
        }),
        |_| {},
    )
}

fn seed(dir: &Path) {
    let h = harness(dir, None);
    h.handle().enqueue("write once");
    block_on(Recovery::initialize(&Store(dir.into()), key(), &h)).unwrap();
}

fn child(dir: &Path, role: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "child_entry"])
        .env("THIS_RECOVERY_FIXTURE", dir)
        .env("THIS_RECOVERY_ROLE", role);
    command
}

#[test]
fn child_entry() {
    let Some(dir) = std::env::var_os("THIS_RECOVERY_FIXTURE").map(PathBuf::from) else {
        return;
    };
    let role = std::env::var("THIS_RECOVERY_ROLE").unwrap();
    let store = Box::leak(Box::new(Store(dir.clone())));
    block_on(async {
        let mut recovery = Recovery::open(store, &key()).await.unwrap();
        let active: Active = Rc::default();
        let h = Rc::new(harness(&dir, (role == "crash").then(|| active.clone())));
        recovery.restore(&h).unwrap();
        if role.starts_with("writer") {
            fs::write(dir.join(&role), []).unwrap();
            await_until(|| dir.join("start").exists());
        }
        match recovery.admit(role.clone(), &h).await {
            Err(RecoveryError::Conflict) if role.starts_with("writer") => return,
            Err(RecoveryError::Store(_)) if role == "failed" => return,
            other => other.unwrap(),
        }
        assert_ne!(role, "failed", "store failure must prevent execution");
        if role == "before" {
            process::exit(87);
        }

        if role == "crash" {
            *active.borrow_mut() = Some((h.clone(), recovery));
            h.resume().await;
            panic!("effect returned instead of simulating process death");
        }
        recovery.arm_receipts(&h).unwrap();
        assert_eq!(h.resume().await, Some(Stop::Done));
        let receipt = recovery.take_receipt(&h).unwrap();
        recovery.finish_clean(&h, &receipt).await.unwrap();
    });
}

#[test]
fn crash_after_write_freezes_old_run_and_preserves_held_user_input() {
    let temp = Temp::make();
    seed(&temp.0);
    assert_eq!(child(&temp.0, "crash").status().unwrap().code(), Some(86));
    let store = Store(temp.0.clone());
    let h = harness(&temp.0, None);
    block_on(async {
        let mut reopened = Recovery::open(&store, &key()).await.unwrap();
        assert_eq!(
            reopened.phase(),
            &Phase::InFlight {
                run: "crash".into()
            }
        );
        assert_eq!(
            reopened
                .pending()
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>(),
            ["held during tool"]
        );
        assert!(matches!(
            reopened.restore(&h),
            Err(RecoveryError::Interrupted)
        ));
        assert!(matches!(
            reopened.admit("again".into(), &h).await,
            Err(RecoveryError::Interrupted)
        ));
        assert!(matches!(
            reopened.arm_receipts(&h),
            Err(RecoveryError::Interrupted)
        ));
        assert!(h.handle().pending().is_empty());
        assert!(h.pending_permissions().is_empty());
    });
    assert_eq!(
        fs::read_to_string(temp.0.join("external-effect")).unwrap(),
        "one write\n"
    );
}

#[test]
fn crash_after_admission_before_first_effect_does_not_infer_completion() {
    let temp = Temp::make();
    seed(&temp.0);
    assert_eq!(child(&temp.0, "before").status().unwrap().code(), Some(87));
    assert!(!temp.0.join("external-effect").exists());
    let store = Store(temp.0.clone());
    let reopened = block_on(Recovery::open(&store, &key())).unwrap();
    assert!(matches!(reopened.phase(), Phase::InFlight { .. }));
    assert_eq!(reopened.pending()[0].text, "write once");
    let h = harness(&temp.0, None);
    assert!(matches!(
        reopened.restore(&h),
        Err(RecoveryError::Interrupted)
    ));
}

#[test]
fn two_processes_share_one_admission_and_store_failure_attempts_no_effect() {
    let temp = Temp::make();
    seed(&temp.0);
    fs::write(temp.0.join("fail-save"), []).unwrap();
    assert!(child(&temp.0, "failed").status().unwrap().success());
    assert!(!temp.0.join("external-effect").exists());
    fs::remove_file(temp.0.join("fail-save")).unwrap();

    let mut a = child(&temp.0, "writer-a").spawn().unwrap();
    let mut b = child(&temp.0, "writer-b").spawn().unwrap();
    await_until(|| temp.0.join("writer-a").exists() && temp.0.join("writer-b").exists());
    fs::write(temp.0.join("start"), []).unwrap();
    assert!(a.wait().unwrap().success() && b.wait().unwrap().success());
    assert_eq!(
        fs::read_to_string(temp.0.join("external-effect")).unwrap(),
        "one write\n"
    );
    let store = Store(temp.0.clone());
    let recovered = block_on(Recovery::open(&store, &key())).unwrap();
    assert_eq!(recovered.phase(), &Phase::Idle);
    let h = harness(&temp.0, None);
    recovered.restore(&h).unwrap();
    assert!(h.handle().pending().is_empty());
}

#[test]
fn validates_scope_and_formats_and_never_admits_an_uncertain_terminal_receipt() {
    let temp = Temp::make();
    seed(&temp.0);
    let store = Store(temp.0.clone());
    let h = Harness::new(
        "fixture",
        Limits {
            max_tours: 0,
            ..Limits::default()
        },
        Rc::new(Engine(RefCell::new(false))),
        Rc::new(Tool {
            dir: temp.0.clone(),
            crash: None,
        }),
        |_| {},
    );
    block_on(async {
        let mut recovery = Recovery::open(&store, &key()).await.unwrap();
        let mut foreign = key();
        foreign.scope = "other".into();
        assert!(matches!(
            Recovery::open(&store, &foreign).await,
            Err(RecoveryError::WrongScope)
        ));
        recovery.restore(&h).unwrap();
        recovery.admit("unknown".into(), &h).await.unwrap();
        recovery.arm_receipts(&h).unwrap();
        assert_eq!(h.resume().await, Some(Stop::Budget));
        let receipt = recovery.take_receipt(&h).unwrap();
        assert!(!temp.0.join("external-effect").exists());
        assert!(matches!(
            recovery.finish_clean(&h, &receipt).await,
            Err(RecoveryError::UnconfirmedEffects)
        ));
        let opened = Recovery::open(&store, &key()).await.unwrap();
        assert!(matches!(opened.phase(), Phase::InFlight { .. }));

        let path = temp.0.join("checkpoint");
        let record = fs::read(&path).unwrap();
        let mut bad: Value = serde_json::from_slice(&record).unwrap();
        bad["format"] = json!(17);
        bad["phase"] = json!({"future":"foreign"});
        fs::write(&path, bad.to_string()).unwrap();
        assert!(matches!(
            Recovery::open(&store, &key()).await,
            Err(RecoveryError::UnsupportedFormat(17))
        ));
        let mut bad: Value = serde_json::from_slice(&record).unwrap();
        bad["snapshot"]["version"] = json!(99);
        fs::write(&path, bad.to_string()).unwrap();
        assert!(matches!(
            Recovery::open(&store, &key()).await,
            Err(RecoveryError::UnsupportedSnapshot(99))
        ));
    });
}

#[test]
fn old_permission_ticket_cannot_answer_a_reused_request_number() {
    let temp = Temp::make();
    let store = Store(temp.0.clone());
    let first = harness(&temp.0, None).with_grants(Grants::new());
    let second = harness(&temp.0, None).with_grants(Grants::new());
    block_on(async {
        first.handle().enqueue("request old permission");
        let mut old = Recovery::initialize(&store, key(), &first).await.unwrap();
        old.admit("first".into(), &first).await.unwrap();
        first.resume().await.unwrap();
        let old_id = first.pending_permissions()[0].0;
        let old_ticket = old.permission_ticket(&first, old_id).unwrap();
        let restarted = Recovery::open(&store, &key()).await.unwrap();
        assert!(!restarted.answer_permission(&second, &old_ticket, true));
        assert!(second.pending_permissions().is_empty());

        // Test a later, separately initialized lifecycle on the same key. The
        // old unresolved record is never cleared by the Recovery API.
        let mut next_record: Value =
            serde_json::from_slice(&fs::read(temp.0.join("checkpoint")).unwrap()).unwrap();
        next_record["phase"] = json!({"state": "idle"});
        fs::write(temp.0.join("checkpoint"), next_record.to_string()).unwrap();
        let mut second_lifecycle = Recovery::open(&store, &key()).await.unwrap();
        second_lifecycle.restore(&second).unwrap();
        second_lifecycle
            .admit("second".into(), &second)
            .await
            .unwrap();
        second.resume().await.unwrap();
        let new_id = second.pending_permissions()[0].0;
        assert_eq!(old_id, new_id, "discriminating case: request number reused");
        assert!(!second_lifecycle.answer_permission(&second, &old_ticket, true));
        let current = second_lifecycle.permission_ticket(&second, new_id).unwrap();
        assert!(second_lifecycle.answer_permission(&second, &current, false));
        assert!(!temp.0.join("external-effect").exists());
    });
}

#[test]
fn old_clean_receipt_cannot_finish_the_next_admission_of_the_same_session() {
    let temp = Temp::make();
    let store = Store(temp.0.clone());
    let h = harness(&temp.0, None);
    let unrelated = harness(&temp.0, None);
    block_on(async {
        h.handle().enqueue("first");
        let mut recovery = Recovery::initialize(&store, key(), &h).await.unwrap();
        recovery.admit("first".into(), &h).await.unwrap();
        recovery.arm_receipts(&h).unwrap();
        assert_eq!(h.resume().await, Some(Stop::Done));
        let old = recovery.take_receipt(&h).unwrap();
        recovery.finish_clean(&h, &old).await.unwrap();

        h.handle().enqueue("second");
        recovery.admit("second".into(), &h).await.unwrap();
        assert!(matches!(
            recovery.arm_receipts(&unrelated),
            Err(RecoveryError::WrongAdmission)
        ));
        assert!(matches!(
            recovery.take_receipt(&unrelated),
            Err(RecoveryError::WrongAdmission)
        ));
        assert!(matches!(
            recovery.save_queue(&unrelated).await,
            Err(RecoveryError::WrongAdmission)
        ));
        recovery.arm_receipts(&h).unwrap();
        unrelated.handle().enqueue("unrelated clean turn");
        assert_eq!(unrelated.resume().await, Some(Stop::Done));
        assert!(matches!(
            recovery.take_receipt(&h),
            Err(RecoveryError::UnconfirmedEffects)
        ));
        let admitted = recovery.revision();
        assert!(matches!(
            recovery.finish_clean(&h, &old).await,
            Err(RecoveryError::WrongAdmission)
        ));
        let rebooted = Recovery::open(&store, &key()).await.unwrap();
        assert_eq!(rebooted.revision(), admitted);
        assert!(matches!(rebooted.phase(), Phase::InFlight { run } if run == "second"));
        assert_eq!(h.resume().await, Some(Stop::Done));
        let new = recovery.take_receipt(&h).unwrap();
        assert!(matches!(
            recovery.arm_receipts(&h),
            Err(RecoveryError::WrongAdmission)
        ));
        fs::write(temp.0.join("fail-save"), []).unwrap();
        assert!(matches!(
            recovery.finish_clean(&h, &new).await,
            Err(RecoveryError::Store(_))
        ));
        assert_eq!(recovery.revision(), admitted);
        fs::remove_file(temp.0.join("fail-save")).unwrap();
        recovery.finish_clean(&h, &new).await.unwrap(); // same immutable receipt
    });
}

#[test]
fn over_budget_inline_image_is_rejected_without_committing_the_tentative_queue() {
    use this_harness::{ImagePart, ImageSource};
    let temp = Temp::make();
    let store = Store(temp.0.clone());
    let h = harness(&temp.0, None);
    block_on(async {
        h.handle().enqueue("accepted");
        let mut recovery = Recovery::initialize(&store, key(), &h).await.unwrap();
        let original = fs::read(temp.0.join("checkpoint")).unwrap();
        // Encoding six MiB of raw bytes produces an eight-MiB string before
        // metadata, escapes, or any of the rest of the checkpoint.
        let inline = ImagePart::new(
            "image/png",
            ImageSource::Base64("A".repeat(MAX_RECOVERY_BYTES)),
        );
        h.handle().enqueue_with_images("provisional", vec![inline]);
        assert!(matches!(
            recovery.save_queue(&h).await,
            Err(RecoveryError::TooLarge)
        ));
        assert!(matches!(
            recovery.admit("must-not-dispatch".into(), &h).await,
            Err(RecoveryError::TooLarge)
        ));
        assert_eq!(recovery.revision(), 1);
        assert_eq!(fs::read(temp.0.join("checkpoint")).unwrap(), original);
        let reopened = Recovery::open(&store, &key()).await.unwrap();
        assert_eq!(reopened.pending().len(), 1);
        assert_eq!(reopened.pending()[0].text, "accepted");
        assert!(!temp.0.join("external-effect").exists());
    });
}

struct AddText;
#[async_trait(?Send)]
impl Transport for AddText {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        Ok(Reply {
            text: "done ".repeat(512),
            calls: Vec::new(),
            finish: Finish::Stop,
            served: None,
            usage: None,
        })
    }
}

#[test]
fn clean_finish_exceeding_limit_preserves_exact_inflight_record() {
    let temp = Temp::make();
    let store = Store(temp.0.clone());
    let h = Harness::new(
        "fixture",
        Limits {
            context_budget: None,
            ..Limits::default()
        },
        Rc::new(AddText),
        Rc::new(Tool {
            dir: temp.0.clone(),
            crash: None,
        }),
        |_| {},
    );
    block_on(async {
        h.seed(vec![this_harness::Message::user(
            "t".repeat(MAX_RECOVERY_BYTES - 1024),
        )]);
        h.handle().enqueue("new turn");
        let mut recovery = Recovery::initialize(&store, key(), &h).await.unwrap();
        recovery.admit("near-cap".into(), &h).await.unwrap();
        recovery.arm_receipts(&h).unwrap();
        let admitted = fs::read(temp.0.join("checkpoint")).unwrap();
        assert!(admitted.len() > MAX_RECOVERY_BYTES - 1024);
        assert_eq!(h.resume().await, Some(Stop::Done));
        let receipt = recovery.take_receipt(&h).unwrap();
        assert!(matches!(
            recovery.finish_clean(&h, &receipt).await,
            Err(RecoveryError::TooLarge)
        ));
        assert_eq!(fs::read(temp.0.join("checkpoint")).unwrap(), admitted);
        let reopened = Recovery::open(&store, &key()).await.unwrap();
        assert!(matches!(reopened.phase(), Phase::InFlight { run } if run == "near-cap"));
        assert!(matches!(
            reopened.restore(&h),
            Err(RecoveryError::Interrupted)
        ));
    });
}
