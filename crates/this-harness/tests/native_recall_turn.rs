//! Opt-in integration witness: a real Harness turn, a disposable Obrain
//! graph, and a real native engine. Not a general provider or an Atelier adapter.
#![cfg(all(feature = "providers", not(target_arch = "wasm32")))]

use std::{
    cell::{Cell, RefCell},
    process::Command,
    rc::Rc,
};

use async_trait::async_trait;
use serde_json::Value;
use this_harness::{
    Cancel, Code, Delta, Event, Failure, Finish, Harness, Limits, Message, Outcome, Reply, Request,
    Running, Stop, ToolCall, ToolSpec, Toolbox, Transport,
    native_recall::{LocalEndpoint, LocalJspace, RecallBinding, resume_selected_async},
};

const QUESTION: &str = "The registered label is";
const SELECT: &str = "MATCH (p:RecallState) WHERE p.principal = 'alice' AND p.scope = 'study' AND p.session = 'local' AND p.proof = 'demo' AND p.eligible = true RETURN p.rev AS revision, p.state AS state";
const REVOKE: &str = "MATCH (p:RecallState) WHERE p.principal = 'alice' AND p.scope = 'study' AND p.session = 'local' AND p.proof = 'demo' SET p.eligible = false";

fn gql(query: &str) -> Value {
    let output = Command::new(std::env::var("THIS_OBRAIN_CLI").expect("local CLI"))
        .args([
            "query",
            &std::env::var("THIS_OBRAIN_GRAPH").expect("disposable graph"),
            query,
        ])
        .output()
        .expect("start local CLI");
    assert!(output.status.success(), "synthetic GQL query failed");
    serde_json::from_slice(&output.stdout).expect("GQL JSON")
}

async fn query_graph(query: &'static str) -> Value {
    tokio::task::spawn_blocking(move || gql(query))
        .await
        .expect("disposable graph worker")
}

struct Witness {
    engine: LocalJspace,
    addr: LocalEndpoint,
    revoke_on_return: bool,
    wrong_scope: bool,
    admitted: Cell<usize>,
    reads: Cell<usize>,
}

impl Witness {
    async fn current(&self) -> Option<RecallBinding> {
        let data = query_graph(SELECT).await;
        let rows = data.as_array().unwrap();
        let [row] = rows.as_slice() else { return None };
        let revision = row["revision"].as_str()?.trim_matches('"').to_owned();
        if revision.len() != 64 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let state_ref = row["state"].as_str()?.trim_matches('"').to_owned();
        Some(RecallBinding {
            principal: "alice".into(),
            space: "study".into(),
            session: "local".into(),
            proof: "demo".into(),
            revision,
            state_ref,
            endpoint: self.addr,
        })
    }
}

#[async_trait(?Send)]
impl Transport for Witness {
    async fn stream(
        &self,
        req: &Request,
        cancel: &Cancel,
        _delta: Delta,
    ) -> Result<Reply, Failure> {
        let thread = req.thread();
        // This fixture accepts only a single text turn and has no fallback.
        let [
            Message::User {
                content,
                images,
                audio,
                ..
            },
        ] = thread.as_slice()
        else {
            return Err(Failure::new(Code::Provider, "outside synthetic witness"));
        };
        if !req.tools().is_empty() || !images.is_empty() || !audio.is_empty() {
            return Err(Failure::new(Code::Provider, "outside synthetic witness"));
        }
        let denied = || Failure::new(Code::Provider, "proof absent or changed");
        let mut selected = self.current().await.ok_or_else(denied)?;
        if self.wrong_scope {
            selected.space = "other".into();
        }
        let answer = resume_selected_async(&self.engine, &selected, content, 1, async || {
            let n = self.reads.get() + 1;
            self.reads.set(n);
            if n == 2 && self.revoke_on_return {
                query_graph(REVOKE).await;
            }
            self.current().await
        })
        .await
        .map_err(|_| denied())?;
        if cancel.is_cancelled() {
            return Err(Failure::new(Code::Aborted, "cancelled"));
        }
        self.admitted.set(self.admitted.get() + 1);
        Ok(Reply {
            text: answer.text,
            calls: Vec::new(),
            finish: Finish::Stop,
            served: None,
            usage: None,
        })
    }
}

struct NoTools;

#[async_trait(?Send)]
impl Toolbox for NoTools {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }
    async fn call(&self, _: &ToolCall) -> Outcome {
        panic!("this witness must never call a tool")
    }
}

async fn turn(
    addr: LocalEndpoint,
    wrong_scope: bool,
    revoke: bool,
) -> (Running, Vec<Event>, usize, usize) {
    let witness = Rc::new(Witness {
        engine: LocalJspace::new(addr).unwrap(),
        addr,
        revoke_on_return: revoke,
        wrong_scope,
        admitted: Cell::new(0),
        reads: Cell::new(0),
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let output = events.clone();
    let harness = Harness::new(
        "",
        Limits::default(),
        witness.clone(),
        Rc::new(NoTools),
        move |event| {
            output.borrow_mut().push(event);
        },
    );
    let run = harness.send(QUESTION).await;
    let observed = events.take();
    (run, observed, witness.admitted.get(), witness.reads.get())
}

#[tokio::test]
#[ignore = "requires a disposable Obrain graph and a trusted local llama-obrain"]
async fn live_turn_seals_scope_and_revision() {
    let graph = std::path::PathBuf::from(std::env::var("THIS_OBRAIN_GRAPH").unwrap());
    assert_eq!(
        std::fs::read_to_string(graph.join(".synthetic-native-recall"))
            .as_deref()
            .ok(),
        Some("disposable harness recall witness\n"),
        "refusing to alter a graph that was not provisioned by the witness"
    );
    let addr = std::env::var("THIS_JSPACE_ADDR").unwrap().parse().unwrap();
    let (run, events, admitted, reads) = turn(addr, false, false).await;
    assert_eq!(run, Running::Ran(Stop::Done));
    assert_eq!((admitted, reads), (1, 2));
    assert!(events.iter().any(
        |e| matches!(e, Event::Stopped { stop: Stop::Done, text, .. } if text.trim() == "blue")
    ));

    for (wrong_scope, revoke, expected_reads) in
        [(true, false, 1), (false, true, 2), (false, false, 0)]
    {
        let (run, events, admitted, reads) = turn(addr, wrong_scope, revoke).await;
        assert!(matches!(run, Running::Ran(Stop::Failed(_))), "{run:?}");
        assert_eq!((admitted, reads), (0, expected_reads));
        assert!(events.iter().all(|e| match e {
            Event::Delta { .. } => false,
            Event::Stopped { text, .. } => text.trim().is_empty(),
            _ => true,
        }));
    }
    let other = gql(
        "MATCH (p:RecallState) WHERE p.principal = 'bob' AND p.scope = 'other' AND p.eligible = true RETURN p.rev AS revision",
    );
    assert_eq!(other.as_array().unwrap().len(), 1);
}
