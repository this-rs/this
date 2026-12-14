//! Produce a standalone JSON witness from an actual Harness tool call. The
//! model transport is scripted; no model, credential or network is required.
use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::Value;
use std::{cell::RefCell, io::Read, rc::Rc};
use this_harness::{
    Cancel, Delta, Failure, Finish, Harness, Limits, Reply, Request, ToolCall, Transport,
    exact_smith::{SmithEvidenceSink, SmithStorageError, SmithTool, SmithWitness, TOOL},
};

struct AskOnce(RefCell<Option<Value>>);

#[async_trait(?Send)]
impl Transport for AskOnce {
    async fn stream(&self, request: &Request, _: &Cancel, emit: Delta) -> Result<Reply, Failure> {
        if let Some(matrix) = self.0.borrow_mut().take() {
            assert!(request.tools().iter().any(|tool| tool.name == TOOL));
            return Ok(Reply {
                finish: Finish::Tools,
                calls: vec![ToolCall {
                    id: "smith-demo".into(),
                    name: TOOL.into(),
                    arguments: serde_json::json!({"matrix":matrix}),
                }],
                ..Reply::default()
            });
        }
        let conclusion = "The exact calculator has returned.";
        emit(conclusion);
        Ok(Reply {
            finish: Finish::Stop,
            text: conclusion.into(),
            ..Reply::default()
        })
    }
}

#[derive(Default)]
struct Capture(RefCell<Option<SmithWitness>>);
#[async_trait(?Send)]
impl SmithEvidenceSink for Capture {
    async fn record_verified(
        &self,
        witness: &SmithWitness,
        cancel: &Cancel,
    ) -> Result<(), SmithStorageError> {
        if cancel.is_cancelled() || witness.verify().is_err() {
            return Err(SmithStorageError);
        }
        self.0.replace(Some(witness.clone()));
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut raw = Vec::new();
    std::io::stdin().take(4097).read_to_end(&mut raw)?;
    if raw.len() > 4096 {
        return Err("stdin exceeds 4096 bytes".into());
    }
    let input = serde_json::from_slice(&raw)?;
    let capture = Rc::new(Capture::default());
    let harness = Harness::new(
        "Compute an exact normal form.",
        Limits::default(),
        Rc::new(AskOnce(RefCell::new(Some(input)))),
        Rc::new(SmithTool::with_evidence(capture.clone())),
        |_| {},
    );
    block_on(harness.send("Calculate Smith normal form."));
    let output = capture.0.borrow_mut().take().ok_or("no verified witness")?;
    println!("{}", serde_json::to_string(&output)?);
    Ok(())
}
