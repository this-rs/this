#![cfg(all(unix, feature = "harness-recovery"))]

use std::{
    cell::Cell, io::ErrorKind, os::unix::fs::PermissionsExt, path::PathBuf, process::Command,
};

use this::durable_harness::FileRecoveryStore;
use this_harness::{
    durable::{RecoveryKey, RecoveryStore},
    persistent_admission::{
        AdmissionError, AdmissionHost, AdmissionLedger, OpaqueId, PinnedCriteria,
    },
    persistent_eval::{Check, Criterion, EvalError, PersistentEval, Status, Trace, digest},
};

const EVIDENCE: &[u8] = b"synthetic tool output: never persist these bytes";

const ADMISSION: &str = "admission-00000001";

struct FixtureHost {
    reviewer: bool,
    next: Cell<u16>,
}

impl AdmissionHost for FixtureHost {
    fn caller(&self) -> Option<OpaqueId> {
        OpaqueId::parse(if self.reviewer {
            "reviewer-00000002"
        } else {
            "proposer-00000001"
        })
    }
    fn attested_evaluator(&self, principal: &str, scope: &str, who: &OpaqueId) -> bool {
        if (principal, scope) != ("owner", "workspace") {
            return false;
        }
        who.as_str() == "reviewer-00000002"
    }
    fn pinned_criteria(&self, principal: &str, scope: &str) -> Option<PinnedCriteria> {
        ((principal, scope) == ("owner", "workspace")).then(|| PinnedCriteria {
            version: 1,
            criteria: vec![Criterion {
                id: "budget".into(),
                check: Check::AtMost {
                    metric: "tokens".into(),
                    bound: 100,
                },
                min_evidence: 1,
            }],
        })
    }
    fn issue_id(&self) -> OpaqueId {
        let n = self.next.get();
        self.next.set(n + 1);
        OpaqueId::parse(&format!("admission-{n:08}")).unwrap()
    }
}

fn trace(run: &str, tokens: u64) -> Trace {
    Trace::new(
        run,
        "done",
        [("tokens".into(), tokens)],
        vec![digest(EVIDENCE)],
    )
    .unwrap()
}

fn key(kind: &str, id: &str) -> RecoveryKey {
    RecoveryKey {
        principal: "owner".into(),
        scope: "workspace".into(),
        conversation: format!("peval/{kind}/{id}"),
    }
}

#[tokio::test]
async fn persistent_eval_native_child() {
    let Some(dir) = std::env::var_os("THIS_PERSISTENT_EVAL_NATIVE_FIXTURE").map(PathBuf::from)
    else {
        return;
    };
    let store = FileRecoveryStore::open(&dir).unwrap();
    let access = PersistentEval::new(&store, "owner", "workspace").unwrap();
    let original = trace("before", 400);
    let revised = trace("after", 40);
    let host = FixtureHost {
        reviewer: false,
        next: Cell::new(1),
    };
    let ledger = AdmissionLedger::new(&store, &host, "owner", "workspace").unwrap();
    access.save_trace(&revised).await.unwrap();
    let admission = ledger
        .propose(&original, &digest(b"synthetic change"))
        .await
        .unwrap();
    assert_eq!(admission.as_str(), ADMISSION);
    std::process::exit(89); // native process exits before any Drop
}

#[tokio::test]
async fn persistent_eval_native_survives_exit_and_promotes_in_one_cas() {
    let temp = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "persistent_eval_native_child", "--nocapture"])
        .env("THIS_PERSISTENT_EVAL_NATIVE_FIXTURE", temp.path())
        .output()
        .unwrap();
    assert_eq!(
        child.status.code(),
        Some(89),
        "child stderr: {}",
        String::from_utf8_lossy(&child.stderr)
    );
    let revised = trace("after", 40);
    let admission = OpaqueId::parse(ADMISSION).unwrap();
    let host = FixtureHost {
        reviewer: true,
        next: Cell::new(2),
    };
    let store = FileRecoveryStore::open(temp.path()).unwrap();
    let access = PersistentEval::new(&store, "owner", "workspace").unwrap();
    let ledger = AdmissionLedger::new(&store, &host, "owner", "workspace").unwrap();
    assert_eq!(access.load_trace(&revised.id).await.unwrap(), revised);
    assert_eq!(ledger.status(&admission).await.unwrap(), Status::Proposed);
    let trace_key = key("trace", &revised.id);
    let bytes = store.load(&trace_key).await.unwrap().unwrap();
    assert!(
        !bytes
            .windows(EVIDENCE.len())
            .any(|window| window == EVIDENCE)
    );
    let mut foreign_key = trace_key.clone();
    foreign_key.scope = "other-workspace".into();
    assert!(matches!(
        PersistentEval::new(&store, "owner", "other-workspace")
            .unwrap()
            .load_trace(&revised.id)
            .await,
        Err(EvalError::Missing)
    ));
    assert_eq!(
        store
            .compare_and_swap(&foreign_key, None, 1, &bytes)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    assert!(store.load(&foreign_key).await.unwrap().is_none());

    let receipt = ledger.evaluate(&admission, &revised.id).await.unwrap();
    let (a, b) = tokio::join!(
        ledger.decide(&admission, &receipt),
        ledger.decide(&admission, &receipt)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let loser = a.err().or_else(|| b.err()).unwrap();
    assert!(matches!(
        loser,
        AdmissionError::Eval(EvalError::Conflict | EvalError::NotPromotable("already decided"))
    ));
    let reopened = FileRecoveryStore::open(temp.path()).unwrap();
    let final_ledger = AdmissionLedger::new(&reopened, &host, "owner", "workspace").unwrap();
    assert!(matches!(
        final_ledger.status(&admission).await.unwrap(),
        Status::Promoted { .. }
    ));
    let admission_key = RecoveryKey {
        principal: "owner".into(),
        scope: "workspace".into(),
        conversation: format!("peval-admission/{ADMISSION}"),
    };
    let admission_bytes = reopened.load(&admission_key).await.unwrap().unwrap();
    let header: serde_json::Value = serde_json::from_slice(&admission_bytes).unwrap();
    let improvement = header["value"]["improvement"].as_str().unwrap();
    let published = reopened
        .load(&key("improvement", improvement))
        .await
        .unwrap()
        .unwrap();
    let header: serde_json::Value = serde_json::from_slice(&published).unwrap();
    assert_eq!(header["revision"], 2);
}
