#![cfg(all(unix, feature = "harness-recovery"))]

use std::{io::ErrorKind, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

use this::durable_harness::FileRecoveryStore;
use this_harness::{
    durable::{RecoveryKey, RecoveryStore},
    persistent_eval::{
        Check, Criterion, EvalError, Improvement, PersistentEval, Status, Subject, Trace, digest,
        evaluate,
    },
};

const EVIDENCE: &[u8] = b"synthetic tool output: never persist these bytes";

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
    let proposal =
        Improvement::propose("proposer", &original, &digest(b"synthetic change")).unwrap();
    access.save_trace(&original).await.unwrap();
    access.save_trace(&revised).await.unwrap();
    access.propose(&proposal).await.unwrap();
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
    let original = trace("before", 400);
    let revised = trace("after", 40);
    let proposal =
        Improvement::propose("proposer", &original, &digest(b"synthetic change")).unwrap();
    let store = FileRecoveryStore::open(temp.path()).unwrap();
    let access = PersistentEval::new(&store, "owner", "workspace").unwrap();
    assert_eq!(access.load_trace(&revised.id).await.unwrap(), revised);
    assert_eq!(
        access.load_improvement(&proposal.id).await.unwrap().status,
        Status::Proposed
    );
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

    let evaluation = evaluate(
        Subject::Improvement(proposal.id.clone()),
        &revised,
        &[Criterion {
            id: "budget".into(),
            check: Check::AtMost {
                metric: "tokens".into(),
                bound: 100,
            },
            min_evidence: 1,
        }],
        "reviewer",
    )
    .unwrap();
    access.save_evaluation(&evaluation).await.unwrap();
    let (a, b) = tokio::join!(
        access.decide(&proposal.id, &evaluation.id),
        access.decide(&proposal.id, &evaluation.id)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let loser = a.err().or_else(|| b.err()).unwrap();
    assert!(matches!(
        loser,
        EvalError::Conflict | EvalError::NotPromotable("already decided")
    ));
    let reopened = FileRecoveryStore::open(temp.path()).unwrap();
    let final_access = PersistentEval::new(&reopened, "owner", "workspace").unwrap();
    assert_eq!(
        final_access
            .load_improvement(&proposal.id)
            .await
            .unwrap()
            .status,
        Status::Promoted {
            evaluation: evaluation.id
        }
    );
    let published = reopened
        .load(&key("improvement", &proposal.id))
        .await
        .unwrap()
        .unwrap();
    let header: serde_json::Value = serde_json::from_slice(&published).unwrap();
    assert_eq!(header["revision"], 2);
}
