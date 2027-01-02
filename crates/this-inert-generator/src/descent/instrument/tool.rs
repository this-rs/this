//! Opt-in read-only host projection. No kernel, grant or threshold mutation.
use super::*;
use async_trait::async_trait;
use this_harness::{Declaration, Outcome, ToolCall, ToolSpec, Toolbox};

pub struct MonitorTool<'a>(pub &'a Monitor);
const NAME: &str = "inspect_measurements";

#[async_trait(?Send)]
impl Toolbox for MonitorTool<'_> {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec{name:NAME.into(),description:"Read the host's versioned observations, instrument contracts, budgets, missing checks and conditional diagnoses.".into(),
            parameters:json!({"type":"object","additionalProperties":false,"properties":{}}),parallel_safe:true}]
    }
    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::reads(NAME)]
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        if call.name != NAME || call.arguments != json!({}) {
            return Outcome::refused("invalid monitor query", "read-only, no arguments");
        }
        Outcome::ok("Host observation snapshot. No new measurement.").with_structured(self.0.view())
    }
}
