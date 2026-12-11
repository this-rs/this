//! Deterministic harness measurement, NOT a tokenizer or a live LLM benchmark.
//! The 101 capabilities and records below are synthetic/anonymized. The captured
//! specs are the actual surfaces passed to this test's transport, not production.
//! The pipeline is preselected: cold discovery would add model requests. These
//! request counts prove orchestration overhead, not a model's planning ability.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use this_harness::exec::{Budget, ExecToolbox};
use this_harness::{
    Cancel, Declaration, Delta, Failure, Finish, Harness, Limits, Message, Outcome, Recorder,
    Reply, Request, Run, Step, Stop, ToolCall, ToolSpec, Toolbox, Transport,
    estimate_request_tokens, estimate_tokens, estimate_tools_tokens,
};

const READS: usize = 20;

#[derive(Default)]
struct Host {
    calls: Cell<usize>,
}

#[async_trait(?Send)]
impl Toolbox for Host {
    fn specs(&self) -> Vec<ToolSpec> {
        (0..101)
            .map(|i| ToolSpec {
                name: match i {
                    0 => "read_record".into(),
                    1 => "ask_user".into(),
                    _ => format!("capability_{i:03}"),
                },
                description: "Synthetic capability: read a numbered record and return its complete metadata. ".repeat(4),
                parameters: json!({"type":"object","properties":{"id":{"type":"integer","minimum":0}},"required":["id"],"additionalProperties":false}),
                parallel_safe: false,
            })
            .collect()
    }
    fn declarations(&self) -> Vec<Declaration> {
        self.specs()
            .iter()
            .map(|s| Declaration::reads(&s.name))
            .collect()
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        assert_eq!(call.name, "read_record");
        let id = call.arguments["id"].as_u64().unwrap();
        self.calls.set(self.calls.get() + 1);
        Outcome::ok(json!({"id":id,"keep":id<3,"content":"x".repeat(8000)}).to_string())
    }
}

fn pipeline() -> Value {
    let records: Vec<_> = (0..READS).map(|id| json!({"id":id})).collect();
    json!({"steps":[
        {"concat":[records],"save":"records"},
        {"map":"$records","call":"read_record","args":{"id":"$.id"},"save":"rows"},
        {"filter":"$rows","when":{"eq":["$.keep",true]},"save":"kept"},
        {"select":"$kept","fields":["id"]}
    ]})
}

struct Engine {
    compact: bool,
    requests: RefCell<Vec<Request>>,
}

#[async_trait(?Send)]
impl Transport for Engine {
    async fn stream(&self, request: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        let turn = self.requests.borrow().len();
        self.requests.borrow_mut().push(request.clone());
        let call = if self.compact && turn == 0 {
            Some(ToolCall {
                id: "batch".into(),
                name: "execute".into(),
                arguments: pipeline(),
            })
        } else if !self.compact && turn < READS {
            Some(ToolCall {
                id: format!("read_{turn}"),
                name: "read_record".into(),
                arguments: json!({"id":turn}),
            })
        } else {
            None
        };
        // The conclusion depends on the received results, not on a canned answer.
        let text = if call.is_none() {
            let rows: Vec<Value> = request
                .thread()
                .iter()
                .filter_map(|m| match m {
                    Message::Tool { content, .. } => Some(serde_json::from_str(content).unwrap()),
                    _ => None,
                })
                .collect();
            let ids: Vec<Value> = if self.compact {
                rows.last().unwrap()["result"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| r["id"].clone())
                    .collect()
            } else {
                rows.iter()
                    .filter(|r| r["keep"] == true)
                    .map(|r| r["id"].clone())
                    .collect()
            };
            serde_json::to_string(&ids).unwrap()
        } else {
            String::new()
        };
        Ok(Reply {
            usage: None,
            served: None,
            text,
            finish: if call.is_some() {
                Finish::Tools
            } else {
                Finish::Stop
            },
            calls: call.into_iter().collect(),
        })
    }
}

#[derive(Default)]
struct Journal(RefCell<Vec<Step>>);
#[async_trait(?Send)]
impl Recorder for Journal {
    async fn step(&self, _: &str, _: &Run, step: &Step) {
        self.0.borrow_mut().push(step.clone());
    }
    async fn stopped(&self, _: &str, _: &Run, _: &Stop) {}
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn measure(compact: bool) -> Value {
    let identity = "STABLE_ENTITY_IDENTITY ".repeat(512);
    let host = Rc::new(Host::default());
    let toolbox: Rc<dyn Toolbox> = if compact {
        Rc::new(ExecToolbox::new(host.clone(), vec!["ask_user".into()], Budget::default()).unwrap())
    } else {
        host.clone()
    };
    let engine = Rc::new(Engine {
        compact,
        requests: RefCell::new(Vec::new()),
    });
    let journal = Rc::new(Journal::default());
    let harness = Harness::new(
        &identity,
        Limits {
            max_tours: 25,
            max_relances: 0,
            context_budget: None,
            budget_ms: None,
            ..Limits::default()
        },
        engine.clone(),
        toolbox,
        |_| {},
    )
    .with_recorder(journal.clone());
    block_on(harness.send("Read records 0 through 19 and return ids whose keep flag is true."));
    let requests = engine.requests.borrow();
    assert!(requests.iter().all(|r| r.system() == identity));
    assert_eq!(host.calls.get(), READS);
    assert_eq!(
        journal
            .0
            .borrow()
            .iter()
            .filter(|s| s.tool == "read_record")
            .count(),
        READS
    );
    let transcript = harness.transcript();
    assert_eq!(transcript.last().unwrap().text(), "[0,1,2]");
    let surface = serde_json::to_value(requests[0].tools()).unwrap();
    let surface_bytes = serde_json::to_vec(&surface).unwrap();
    let final_request = requests.last().unwrap();
    json!({
        "requests":requests.len(), "host_reads":host.calls.get(),
        "identity_bytes":identity.len(), "identity_sha256":hash(identity.as_bytes()),
        "specs_count":requests[0].tools().len(), "specs_bytes":surface_bytes.len(),
        "specs_sha256":hash(&surface_bytes), "specs_estimated_tokens":estimate_tools_tokens(requests[0].tools()),
        "final_request_thread_estimated_tokens":estimate_tokens(&final_request.thread()),
        "final_request_estimated_tokens":estimate_request_tokens(final_request),
        "all_requests_estimated_tokens":requests.iter().map(estimate_request_tokens).sum::<usize>(),
        "final_transcript_estimated_tokens":estimate_tokens(&transcript),
        "final_tool_result_bytes":final_request.thread().iter().rev().find_map(|m| match m {Message::Tool{content,..}=>Some(content.len()), _=>None}),
        "anonymized_transport_specs":surface
    })
}

#[test]
fn twenty_reads_project_three_records_in_two_requests_with_repeatable_estimates() {
    let first = json!({"direct":measure(false),"execute":measure(true)});
    let second = json!({"direct":measure(false),"execute":measure(true)});
    assert_eq!(
        first, second,
        "deterministic measurements must match exactly, stricter than +/-5%"
    );
    assert_eq!(first["direct"]["requests"], 21);
    assert_eq!(first["execute"]["requests"], 2);
    assert_eq!(first["direct"]["specs_count"], 101);
    assert_eq!(first["execute"]["specs_count"], 2);
    assert_eq!(
        first["direct"]["identity_sha256"],
        first["execute"]["identity_sha256"]
    );
    let baseline = first["direct"]["final_transcript_estimated_tokens"]
        .as_u64()
        .unwrap();
    let compact = first["execute"]["final_transcript_estimated_tokens"]
        .as_u64()
        .unwrap();
    assert!(
        compact * 100 <= baseline * 60,
        "at least 40% less final transcript estimate"
    );
    let dossier = json!({"synthetic_not_production":true,"live_llm_benchmark":false,"exact_tokenizer":false,"pipeline_preselected":true,"discovery_calls":0,"estimator":"this_harness: ASCII chars/4 + fixed message/tool overhead; non-ASCII conservative", "runs":2,"identity_preserved":true,"measurements":first});
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = std::env::var_os("THIS_EXEC_MEASURE_OUT") {
        std::fs::write(path, serde_json::to_vec_pretty(&dossier).unwrap()).unwrap();
    }
    let mut summary = dossier;
    for mode in ["direct", "execute"] {
        summary["measurements"][mode]
            .as_object_mut()
            .unwrap()
            .remove("anonymized_transport_specs");
    }
    println!("{}", serde_json::to_string(&summary).unwrap());
}
