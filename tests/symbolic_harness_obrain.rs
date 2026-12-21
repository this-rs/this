#![cfg(feature = "obrain")]

use async_trait::async_trait;
use obrain_common::types::Value;
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    process::Command,
    rc::Rc,
};
use this::storage::ObrainStore;
use this_harness::{
    Cancel, Delta, Event, Failure, Finish, Harness, Limits, Reply, Request, Running, Stop,
    ToolCall, Transport,
};
use this_inert_generator::{
    harness::SymbolicTrialTool,
    symbolic::{Certificate, Claim, MathReceipt},
};

const LABEL: &str = "CheckedMathCertificate";
const CHILD_STORE: &str = "THIS_TEST_SYMBOLIC_STORE";
const CHILD_DIGEST: &str = "THIS_TEST_SYMBOLIC_DIGEST";

struct Script(Cell<bool>);
#[async_trait(?Send)]
impl Transport for Script {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        let first = !self.0.replace(true);
        Ok(Reply {
            text: if first {
                "".into()
            } else {
                "Certificate returned.".into()
            },
            calls: if first {
                vec![ToolCall {
                    id: "math-1".into(),
                    name: "check_symbolic_claim".into(),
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

fn verify(text: &str) {
    let checked: MathReceipt = serde_json::from_str(text).unwrap();
    assert_eq!(checked.claim, Claim::SymmetryAloneForcesCriticalLine);
    assert!(matches!(
        checked.certificate,
        Certificate::ExactCounterexample { .. }
    ));
    assert!(checked.verify());
}

#[tokio::test]
async fn harness_certificate_survives_a_new_process() {
    let captured = Rc::new(RefCell::new(Vec::new()));
    let sink = captured.clone();
    let harness = Harness::new(
        "Compute the host-selected certificate",
        Limits::default(),
        Rc::new(Script(Cell::default())),
        Rc::new(SymbolicTrialTool::from_host(
            Claim::SymmetryAloneForcesCriticalLine,
        )),
        move |event| {
            if let Event::ToolResult {
                id,
                tool,
                text,
                refused: false,
                failed: false,
                ..
            } = event
            {
                assert_eq!(id, "math-1");
                assert_eq!(tool, "check_symbolic_claim");
                sink.borrow_mut().push(text);
            }
        },
    );
    assert!(matches!(
        harness.send("Calculate the certificate").await,
        Running::Ran(Stop::Done)
    ));
    let captured = captured.borrow();
    assert_eq!(captured.len(), 1);
    let text = &captured[0];
    verify(text);

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("math.obrain");
    {
        let store = ObrainStore::open(&path).unwrap();
        let db = store.db();
        let id = db.create_node(&[LABEL]);
        db.set_node_property(id, "receipt", Value::from(text.as_str()));
        store.commit_wal().unwrap();
    }

    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "reverify_in_child", "--ignored"])
        .env(CHILD_STORE, path)
        .env(
            CHILD_DIGEST,
            this_inert_generator::harness::digest(text.as_bytes()),
        )
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
}

#[test]
#[ignore = "spawned by harness_certificate_survives_a_new_process"]
fn reverify_in_child() {
    let store = ObrainStore::open_read_only(std::env::var_os(CHILD_STORE).unwrap()).unwrap();
    let db = store.db();
    let ids = db.store().nodes_by_label(LABEL);
    assert_eq!(ids.len(), 1);
    let node = db.get_node(ids[0]).unwrap();
    let receipt = node
        .get_property("receipt")
        .and_then(|v| v.as_str())
        .unwrap();
    assert_eq!(
        this_inert_generator::harness::digest(receipt.as_bytes()),
        std::env::var(CHILD_DIGEST).unwrap()
    );
    verify(receipt);
}
