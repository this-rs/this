//! Compact tool surface. Execution remains in the harness, not in this wrapper.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use this_agent::cite::SeenLedger;
use this_agent::evidence::{Declaration, Effect};
use this_agent::substrate::{Grant, Grants};

use super::{
    Budget, DEFAULT_MAX_PROJECTION_BYTES, DispatchError, Dispatcher, Pipeline, PipelineError,
};
use crate::ports::forward_call;
pub use crate::ports::{ToolExecution, ToolExecutor};
use crate::{Cancel, Outcome, ToolCall, ToolCallContext, ToolSpec, Toolbox};

pub const EXECUTE: &str = "execute";
pub const EXEC_TIMEOUT_MS: u64 = 60_000;

/// Explicit opt-in; Off returns the identical Rc, not a proxy with changed policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExecMode {
    #[default]
    Off,
    On,
}

impl ExecMode {
    pub fn wrap(
        self,
        inner: Rc<dyn Toolbox>,
        keep: Vec<String>,
        budget: Budget,
    ) -> Result<Rc<dyn Toolbox>, ExecToolboxError> {
        match self {
            Self::Off => Ok(inner),
            Self::On => Ok(Rc::new(ExecToolbox::new(inner, keep, budget)?)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecToolboxError {
    RecursiveExecutor,
    MissingKeptTool(String),
    DuplicateKeptTool(String),
    WrongExecuteGrant(String),
}

impl fmt::Display for ExecToolboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RecursiveExecutor => f.write_str("inner toolbox already exposes execute"),
            Self::MissingKeptTool(name) => write!(f, "keep names an unavailable tool: {name}"),
            Self::DuplicateKeptTool(name) => write!(f, "keep names a tool twice: {name}"),
            Self::WrongExecuteGrant(name) => write!(f, "execute grant names another tool: {name}"),
        }
    }
}
impl std::error::Error for ExecToolboxError {}

/// Host-selected direct tools stay direct. Every other capability is discovered
/// on demand and reached only through a run-scoped executor.
pub struct ExecToolbox {
    inner: Rc<dyn Toolbox>,
    keep: Vec<String>,
    budget: Budget,
    pipeline_filter: Rc<dyn Fn(&ToolSpec) -> bool>,
    direct_filter: Rc<dyn Fn(&ToolSpec) -> bool>,
    execute_grant: Option<Grant>,
    result_renderer: Rc<dyn Fn(Outcome) -> Outcome>,
}

impl ExecToolbox {
    pub fn new(
        inner: Rc<dyn Toolbox>,
        keep: Vec<String>,
        budget: Budget,
    ) -> Result<Self, ExecToolboxError> {
        let specs = inner.specs();
        if specs.iter().any(|s| s.name == EXECUTE) {
            return Err(ExecToolboxError::RecursiveExecutor);
        }
        for (index, name) in keep.iter().enumerate() {
            if keep[..index].contains(name) {
                return Err(ExecToolboxError::DuplicateKeptTool(name.clone()));
            }
            if !specs.iter().any(|s| s.name == *name) {
                return Err(ExecToolboxError::MissingKeptTool(name.clone()));
            }
        }
        Ok(Self {
            inner,
            keep,
            budget,
            pipeline_filter: Rc::new(|_| true),
            direct_filter: Rc::new(|_| false),
            execute_grant: None,
            result_renderer: Rc::new(|outcome| outcome),
        })
    }

    /// Host policy, evaluated against the current inner surface on discovery
    /// and on EVERY sub-call. Hidden peer-private and interactive capabilities
    /// must be excluded here, not only from the transport's top-level specs.
    pub fn with_pipeline_filter(mut self, filter: Rc<dyn Fn(&ToolSpec) -> bool>) -> Self {
        self.pipeline_filter = filter;
        self
    }

    /// Host-defined direct capabilities, including tools appearing after mount.
    /// This does not turn a pipeline denial into a direct permission.
    pub fn with_direct_filter(mut self, filter: Rc<dyn Fn(&ToolSpec) -> bool>) -> Self {
        self.direct_filter = filter;
        self
    }

    /// Host rendering boundary for every execute result, including discovery
    /// and failures. Projection/schema contents remain untrusted tool data.
    /// Direct tools retain their own original rendering path.
    pub fn with_result_renderer(mut self, renderer: Rc<dyn Fn(Outcome) -> Outcome>) -> Self {
        self.result_renderer = renderer;
        self
    }

    /// Explicit host permission for the orchestration meta-tool only. Existing
    /// inner permissions (including an execute refusal) always win.
    pub fn with_execute_grant(mut self, grant: Grant) -> Result<Self, ExecToolboxError> {
        if grant.tool != EXECUTE {
            return Err(ExecToolboxError::WrongExecuteGrant(grant.tool));
        }
        self.execute_grant = Some(grant);
        Ok(self)
    }

    fn available(&self) -> Result<Vec<ToolSpec>, String> {
        let specs = self.inner.specs();
        if specs.iter().any(|s| s.name == EXECUTE) {
            return Err("execute recursion refused: inner toolbox already exposes execute".into());
        }
        Ok(specs
            .into_iter()
            .filter(|s| {
                !self.keep.contains(&s.name)
                    && !(self.direct_filter)(s)
                    && (self.pipeline_filter)(s)
            })
            .collect())
    }

    async fn dispatch(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        context: Option<&ToolCallContext<'_>>,
        executor: Option<&dyn ToolExecutor>,
    ) -> Outcome {
        let outcome = self.dispatch_raw(call, cancel, context, executor).await;
        if call.name == EXECUTE {
            (self.result_renderer)(outcome)
        } else {
            outcome
        }
    }

    async fn dispatch_raw(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        context: Option<&ToolCallContext<'_>>,
        executor: Option<&dyn ToolExecutor>,
    ) -> Outcome {
        if call.name != EXECUTE {
            if !self.keep.contains(&call.name)
                && !self
                    .inner
                    .specs()
                    .iter()
                    .any(|s| s.name == call.name && (self.direct_filter)(s))
            {
                return Outcome::refused(
                    format!(
                        "{} is hidden; discover it and call it through execute",
                        call.name
                    ),
                    "direct call is outside the compact tool surface; use execute",
                );
            }
            return match (context, executor) {
                (Some(context), Some(executor)) => {
                    self.inner
                        .call_with_executor(call, cancel, context, executor)
                        .await
                }
                _ => forward_call(self.inner.as_ref(), call, cancel, context).await,
            };
        }
        if cancel.is_cancelled() {
            return Outcome::failed("execute cancelled", "run cancelled");
        }
        let specs = match self.available() {
            Ok(specs) => specs,
            Err(reason) => return Outcome::refused(reason.clone(), reason),
        };
        // Discovery is data, never a catalogue embedded in the system prompt.
        if call.arguments.get("op").is_some() {
            return self.discover(&call.arguments, &specs);
        }
        let Some(executor) = executor else {
            return Outcome::refused(
                "execute needs a run-scoped ToolExecutor; no inner tool was called",
                "missing execution/permission/journal context",
            );
        };
        let pipeline: Pipeline = match serde_json::from_value(call.arguments.clone()) {
            Ok(pipeline) => pipeline,
            Err(error) => {
                return Outcome::failed(format!("invalid_pipeline: {error}"), "invalid pipeline");
            }
        };
        let dispatcher = ToolboxDispatcher {
            inner: self.inner.as_ref(),
            executor,
            cancel,
            call_id: &call.id,
            next: Cell::new(0),
            interrupted: RefCell::new(None),
            keep: &self.keep,
            filter: self.pipeline_filter.as_ref(),
            direct_filter: self.direct_filter.as_ref(),
        };
        let projection = super::run(&pipeline, &dispatcher, &self.budget).await;
        if cancel.is_cancelled() {
            return Outcome::failed(
                "execute cancelled; completed inner calls remain in the journal",
                "run cancelled",
            );
        }
        if let Some(reason) = dispatcher.interrupted.into_inner() {
            return Outcome::failed(reason.clone(), reason);
        }
        match projection.and_then(|p| p.to_json_bounded(DEFAULT_MAX_PROJECTION_BYTES)) {
            Ok(value) => Outcome::ok(value.to_string()).with_structured(value),
            Err(error @ (PipelineError::Refused { .. } | PipelineError::NeedsHuman { .. })) => {
                Outcome::refused(error.to_string(), error.to_string())
            }
            Err(error) => Outcome::failed(error.to_string(), error.to_string()),
        }
    }

    fn discover(&self, args: &Value, specs: &[ToolSpec]) -> Outcome {
        #[derive(Deserialize)]
        #[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
        enum Discovery {
            Search {
                #[serde(default)]
                query: String,
                #[serde(default = "default_limit")]
                limit: usize,
            },
            Describe {
                #[serde(alias = "query")]
                name: String,
            },
        }
        fn default_limit() -> usize {
            10
        }
        let result = match serde_json::from_value::<Discovery>(args.clone()) {
            Ok(Discovery::Search { query, limit }) => {
                let query = query.to_lowercase();
                let matches: Vec<_> = specs
                    .iter()
                    .filter(|s| {
                        s.name.to_lowercase().contains(&query)
                            || s.description.to_lowercase().contains(&query)
                    })
                    .collect();
                let results: Vec<_> = matches
                    .iter()
                    .take(limit.min(50))
                    .map(|s| {
                        json!({
                            "name": s.name,
                            "description": s.description.chars().take(200).collect::<String>(),
                        })
                    })
                    .collect();
                json!({"tools":results, "total":matches.len(), "truncated":results.len()<matches.len()})
            }
            Ok(Discovery::Describe { name }) => match specs.iter().find(|s| s.name == name) {
                Some(spec) => {
                    json!({"name":spec.name,"description":spec.description,"parameters":spec.parameters})
                }
                None => {
                    return Outcome::refused(
                        format!("unknown tool: {name}"),
                        "tool not in current inner surface",
                    );
                }
            },
            Err(error) => {
                return Outcome::failed(
                    format!("invalid_discovery: {error}"),
                    "invalid discovery request",
                );
            }
        };
        let text = result.to_string();
        if text.len() > DEFAULT_MAX_PROJECTION_BYTES {
            return Outcome::failed(
                "discovery projection too large; search a narrower query",
                "projection too large",
            );
        }
        Outcome::ok(text).with_structured(result)
    }
}

struct ToolboxDispatcher<'a> {
    inner: &'a dyn Toolbox,
    executor: &'a dyn ToolExecutor,
    cancel: &'a Cancel,
    call_id: &'a str,
    next: Cell<usize>,
    interrupted: RefCell<Option<String>>,
    keep: &'a [String],
    filter: &'a dyn Fn(&ToolSpec) -> bool,
    direct_filter: &'a dyn Fn(&ToolSpec) -> bool,
}

#[async_trait(?Send)]
impl Dispatcher for ToolboxDispatcher<'_> {
    async fn call(&self, tool: &str, args: Value) -> Result<Value, DispatchError> {
        if self.cancel.is_cancelled() || self.interrupted.borrow().is_some() {
            return Err(DispatchError::failed("execute cancelled or interrupted"));
        }
        let specs = self.inner.specs();
        if tool == EXECUTE || specs.iter().any(|s| s.name == EXECUTE) {
            return Err(DispatchError::refused("recursive execute is forbidden"));
        }
        if self.keep.iter().any(|name| name == tool)
            || !specs
                .iter()
                .any(|s| s.name == tool && !(self.direct_filter)(s) && (self.filter)(s))
        {
            return Err(DispatchError::refused(format!(
                "{tool} is outside the pipeline surface; use its direct entry if offered"
            )));
        }
        let index = self.next.get();
        self.next.set(index + 1);
        let call = ToolCall {
            id: format!("{}:exec:{index}", self.call_id),
            name: tool.to_owned(),
            arguments: args,
        };
        let execution = self.executor.call(self.inner, &call, self.cancel).await;
        let outcome = execution.outcome;
        if execution.interrupted {
            *self.interrupted.borrow_mut() = Some(outcome.text.clone());
        }
        if execution.needs_human {
            return Err(DispatchError::needs_human(format!(
                "{}; args={}",
                outcome.refused.as_deref().unwrap_or(&outcome.text),
                call.arguments
            )));
        }
        if let Some(reason) = outcome.refused {
            return Err(DispatchError::refused(reason));
        }
        if let Some(reason) = outcome.failed {
            return Err(DispatchError::failed(reason));
        }
        Ok(outcome.structured.unwrap_or_else(|| {
            serde_json::from_str(&outcome.text).unwrap_or(Value::String(outcome.text))
        }))
    }
}

fn execute_spec() -> ToolSpec {
    ToolSpec {
        name: EXECUTE.into(),
        description: "Discover tools with {op:search,query,limit} or {op:describe,name}. Run a bounded JSON pipeline with {steps:[{call:tool,args:{},save:name},...]}. Operations: call,map,filter,select,count,concat,template; paths $name.field and $.field; on_error stop|skip. Only the final projection returns; every inner call keeps its original permissions and journal. Human decisions cannot be answered by a pipeline.".into(),
        parameters: json!({"type":"object","properties":{
            "op":{"type":"string","enum":["search","describe"]},
            "query":{"type":"string","description":"A short literal search term for op=search."},"limit":{"type":"integer","minimum":1,"maximum":50},
            "name":{"type":"string","description":"The exact tool name for op=describe."},"steps":{"type":"array","items":{"type":"object"}},
            "on_error":{"type":"string","enum":["stop","skip"]}
        },"additionalProperties":false}),
    }
}

#[async_trait(?Send)]
impl Toolbox for ExecToolbox {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = vec![execute_spec()];
        let inner = self.inner.specs();
        for name in &self.keep {
            if let Some(spec) = inner.iter().find(|s| s.name == *name) {
                specs.push(spec.clone());
            }
        }
        for spec in inner {
            if !self.keep.contains(&spec.name)
                && spec.name != EXECUTE
                && (self.direct_filter)(&spec)
            {
                specs.push(spec);
            }
        }
        specs
    }
    fn tool_timeout_ms(&self, call: &ToolCall) -> Option<u64> {
        if call.name == EXECUTE {
            Some(EXEC_TIMEOUT_MS)
        } else {
            self.inner.tool_timeout_ms(call)
        }
    }
    fn declarations(&self) -> Vec<Declaration> {
        // Inner declarations are retained for policy/evidence even when schemas
        // are hidden. Execute itself only computes a projection; inner effects
        // keep their own independently checked declarations.
        let mut declarations = self.inner.declarations();
        declarations.push(Declaration::new(EXECUTE, Effect::Note));
        declarations
    }
    fn grants(&self) -> Option<Grants> {
        // None retains the historical harness/static policy. Returning Some
        // with only execute here would shadow and revoke every static grant.
        let mut grants = self.inner.grants()?;
        if !grants.grants.iter().any(|g| g.tool == EXECUTE)
            && let Some(grant) = &self.execute_grant
        {
            grants.put(grant.clone());
        }
        Some(grants)
    }
    fn vus(&self) -> Option<Rc<RefCell<SeenLedger>>> {
        self.inner.vus()
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        self.dispatch(call, &Cancel::new(), None, None).await
    }
    async fn call_with_cancel(&self, call: &ToolCall, cancel: &Cancel) -> Outcome {
        self.dispatch(call, cancel, None, None).await
    }
    async fn call_with_context(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        context: &ToolCallContext<'_>,
    ) -> Outcome {
        self.dispatch(call, cancel, Some(context), None).await
    }
    async fn call_with_executor(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        context: &ToolCallContext<'_>,
        executor: &dyn ToolExecutor,
    ) -> Outcome {
        self.dispatch(call, cancel, Some(context), Some(executor))
            .await
    }
}
