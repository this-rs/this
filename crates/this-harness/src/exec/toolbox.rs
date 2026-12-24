//! Compact tool surface. Execution remains in the harness, not in this wrapper.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use async_trait::async_trait;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use this_agent::cite::SeenLedger;
use this_agent::evidence::{Declaration, Effect};
use this_agent::substrate::{Grant, Grants};

use super::forms::{self, Request};
use super::{
    Budget, DEFAULT_MAX_PROJECTION_BYTES, DispatchError, Dispatcher, PipelineError, discovery,
};
use crate::ports::forward_call;
pub use crate::ports::{ToolExecution, ToolExecutor};
use crate::reserved::{is_reserved, reserved_reason};
use crate::{
    Cancel, LedgerStats, Outcome, ToolCall, ToolCallContext, ToolSpec, Toolbox, UsageLedger,
};

pub const EXECUTE: &str = "execute";
pub const EXEC_TIMEOUT_MS: u64 = 60_000;
/// How many times one run may execute the same `execute` call and get the same
/// failure: the first try and two retries, the same two retries the default
/// policy grants a refusal. The next identical call is not run. A call that
/// differs, or a failure that differs, is not counted.
pub const MAX_IDENTICAL_FAILURES: usize = 3;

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
    usage: Option<Rc<dyn UsageLedger>>,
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
            usage: None,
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

    /// Opt-in usage ledger: `search` and `describe` show each tool's COUNTED facts
    /// (uses, ok, attested successes) and break relevance ties by attested successes.
    /// Never rendered in the system brief or the specs: without it, nothing changes.
    pub fn with_usage(mut self, ledger: Rc<dyn UsageLedger>) -> Self {
        self.usage = Some(ledger);
        self
    }

    /// The ledger's counters for these tools; empty without a ledger.
    async fn usage_of(&self, names: Vec<String>) -> BTreeMap<String, LedgerStats> {
        match &self.usage {
            Some(ledger) => ledger.stats(&names).await,
            None => BTreeMap::new(),
        }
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
        // A reserved name (the catalogue, `execute`, `mcp_*`, `delegate`) is never a
        // pipeline step, whatever the host policy says: one list, `crate::reserved`.
        Ok(specs
            .into_iter()
            .filter(|s| {
                !is_reserved(&s.name)
                    && !self.keep.contains(&s.name)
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
        if call.name != EXECUTE {
            return self.dispatch_raw(call, cancel, context, executor).await;
        }
        // The marker makes a failure cause identify the call that produced it:
        // the run journal is then enough to recognise a repetition.
        let marker = format!(" [execute call {}]", request_key(&call.arguments));
        if let Some(executor) = executor
            && let Some((cause, times)) = repeated(&executor.failure_causes(EXECUTE), &marker)
            && times >= MAX_IDENTICAL_FAILURES
        {
            return self.rendered(
                interrupted_repeat(&call.arguments, &cause, times),
                Some(&marker),
            );
        }
        let outcome = self.dispatch_raw(call, cancel, context, executor).await;
        // A pending human decision may be granted at any moment: never counted.
        let pending = outcome
            .refused
            .as_deref()
            .is_some_and(|r| r.starts_with("needs_a_human"));
        let counted = !pending && !cancel.is_cancelled();
        self.rendered(outcome, counted.then_some(marker.as_str()))
    }

    /// The host renders the result, THEN the marker is sealed on what it
    /// returned. A renderer may rewrite a cause from end to end (a host that
    /// encloses untrusted output does): the repetition guard reads the marker
    /// in the run journal, so it must not depend on any host keeping it.
    fn rendered(&self, outcome: Outcome, marker: Option<&str>) -> Outcome {
        let mut outcome = (self.result_renderer)(outcome);
        if let Some(marker) = marker {
            for cause in [&mut outcome.refused, &mut outcome.failed]
                .into_iter()
                .flatten()
            {
                if !cause.ends_with(marker) {
                    cause.push_str(marker);
                }
            }
        }
        outcome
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
                    self.unknown_tool_hint(call).unwrap_or_else(|| {
                        format!(
                            "{} is not a direct tool; find tools with execute {}",
                            call.name,
                            json!({"op":"search","query":call.name})
                        )
                    }),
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
        // A shape error is decided before any effect, and identical arguments
        // always give it again: the loop may stop a run that repeats it.
        let request = match forms::parse(&call.arguments) {
            Ok(request) => request,
            Err(message) => {
                let text = format!("invalid_execute: {message}");
                return Outcome::invalid_arguments(text.clone(), text);
            }
        };
        // Discovery is data, never a catalogue embedded in the system prompt.
        let (pipeline, single) = match request {
            Request::Search { query, limit } => {
                let names = if self.usage.is_some() {
                    discovery::search(&specs, &query)
                        .0
                        .iter()
                        .map(|s| s.name.clone())
                        .collect()
                } else {
                    Vec::new()
                };
                let usage = self.usage_of(names).await;
                return search(&specs, &query, limit, &usage);
            }
            Request::Describe { name } => {
                let usage = self.usage_of(vec![name.clone()]).await;
                return self.describe(&specs, &name, &usage);
            }
            Request::Single { name, args } => (forms::single(name, args), true),
            Request::Pipeline(pipeline) => (pipeline, false),
        };
        let Some(executor) = executor else {
            return Outcome::refused(
                "execute needs a run-scoped ToolExecutor; no inner tool was called",
                "missing execution/permission/journal context",
            );
        };
        let dispatcher = ToolboxDispatcher {
            inner: self.inner.as_ref(),
            executor,
            cancel,
            call_id: &call.id,
            next: Cell::new(0),
            interrupted: RefCell::new(None),
            invalid: Cell::new(false),
            output: RefCell::new(None),
            done: RefCell::new(Vec::new()),
            cut: RefCell::new(None),
            keep: &self.keep,
            filter: self.pipeline_filter.as_ref(),
            direct_filter: self.direct_filter.as_ref(),
        };
        let projection = super::run(&pipeline, &dispatcher, &self.budget).await;
        if cancel.is_cancelled() {
            return Outcome::failed(
                stopped(
                    &dispatcher.done.into_inner(),
                    dispatcher.cut.into_inner().as_ref(),
                ),
                "run cancelled",
            );
        }
        if let Some(reason) = dispatcher.interrupted.into_inner() {
            return Outcome::failed(reason.clone(), reason);
        }
        // One inner call that refused its parameters before any effect says the
        // same about the whole request.
        let invalid = single && dispatcher.invalid.get();
        let output = dispatcher.output.take();
        match projection.and_then(|p| p.to_json_bounded(DEFAULT_MAX_PROJECTION_BYTES)) {
            Ok(value) => Outcome::ok(value.to_string()).with_structured(value),
            Err(
                error @ (PipelineError::Empty
                | PipelineError::MissingOp(_)
                | PipelineError::AmbiguousOp { .. }),
            ) => {
                // Validated before the first call.
                let text = format!(
                    "{error}. Each step needs one operation, e.g. execute {}",
                    json!({"op":"call","steps":[{"call":"tool_name","args":{}}]})
                );
                Outcome::invalid_arguments(text.clone(), text)
            }
            Err(error @ PipelineError::Refused { .. }) if invalid => {
                Outcome::invalid_arguments(error.to_string(), error.to_string())
            }
            Err(error @ PipelineError::Refused { .. }) => {
                Outcome::refused(with_output(&error, output), error.to_string())
            }
            Err(error @ PipelineError::NeedsHuman { .. }) => Outcome::refused(
                format!(
                    "{error}. If the tool is only reachable through execute, send this same execute call again once the person has answered"
                ),
                error.to_string(),
            ),
            Err(error @ PipelineError::Dispatch { .. }) => {
                Outcome::failed(with_output(&error, output), error.to_string())
            }
            Err(error) => Outcome::failed(error.to_string(), error.to_string()),
        }
    }

    /// Whether the model sees `name` in its own tool list.
    fn is_direct(&self, spec: &ToolSpec) -> bool {
        self.keep.contains(&spec.name) || (self.direct_filter)(spec)
    }

    fn describe(
        &self,
        specs: &[ToolSpec],
        name: &str,
        usage: &BTreeMap<String, LedgerStats>,
    ) -> Outcome {
        let hidden = specs.iter().find(|s| s.name == name).cloned();
        let direct = hidden.is_none();
        // A direct tool is described only if the pipeline policy also admits it.
        let spec = hidden.or_else(|| {
            self.inner
                .specs()
                .into_iter()
                .find(|s| s.name == name && self.is_direct(s) && (self.pipeline_filter)(s))
        });
        match spec {
            Some(spec) => {
                let mut described = json!({
                    "name":spec.name,
                    "description":spec.description,
                    "parameters":spec.parameters,
                    "how_to_call":discovery::how_to_call(&spec, direct),
                });
                if let Some(facts) = discovery::usage_of(usage, &spec.name) {
                    described["usage"] = facts;
                }
                projected(described)
            }
            None if self
                .inner
                .specs()
                .iter()
                .any(|s| s.name == name && self.is_direct(s)) =>
            {
                Outcome::refused(
                    format!(
                        "{name} is a direct tool: call it by its own name, not through execute"
                    ),
                    "tool not in current inner surface",
                )
            }
            None => Outcome::refused(
                format!(
                    "unknown tool: {name}. Find the exact name with execute {}",
                    json!({"op":"search","query":name})
                ),
                "tool not in current inner surface",
            ),
        }
    }
}

fn search(
    specs: &[ToolSpec],
    query: &str,
    limit: usize,
    usage: &BTreeMap<String, LedgerStats>,
) -> Outcome {
    let (matches, partial) = discovery::search_ranked(specs, query, usage);
    let results: Vec<_> = matches
        .iter()
        .take(limit.min(50))
        .map(|s| {
            let mut entry = json!({
                "name": s.name,
                "description": preview(&s.description, 200),
            });
            if let Some(facts) = discovery::usage_of(usage, &s.name) {
                entry["usage"] = facts;
            }
            entry
        })
        .collect();
    let mut result =
        json!({"tools":results, "total":matches.len(), "truncated":results.len()<matches.len()});
    if partial {
        result["partial"] = json!(true);
    }
    result["next"] = match matches.first() {
        Some(first) => json!(format!(
            "These are not direct tools. Call one with execute {}; execute {} gives its parameters.",
            json!({"op":"call","name":first.name,"args":{}}),
            json!({"op":"describe","name":first.name})
        )),
        None => json!(format!(
            "No match. Try fewer words, or list everything with execute {}",
            json!({"op":"search","query":""})
        )),
    };
    projected(result)
}

/// L'aperçu borné d'une description. Une description enfermée (`untrusted`, comme celles des
/// outils MCP) est coupée dans son CORPS : l'ouverture et la fermeture du conteneur restent,
/// sans quoi le texte non fiable déborderait sur la suite de la projection. Le corps a déjà
/// été assaini à l'enfermement ; en couper la fin ne peut pas forger une balise.
fn preview(description: &str, max_chars: usize) -> String {
    let tag = this_agent::untrusted::TAG;
    if description.starts_with(&format!("<{tag} id=\""))
        && let (Some(first), Some(last)) = (description.find('\n'), description.rfind('\n'))
    {
        let tail = &description[last + 1..];
        if first < last && tail.starts_with(&format!("</{tag} id=\"")) {
            let head = &description[..first];
            let body = &description[first + 1..last];
            let mut cut: String = body.chars().take(max_chars).collect();
            if body.chars().count() > max_chars {
                cut.push('…');
            }
            return format!("{head}\n{cut}\n{tail}");
        }
    }
    description.chars().take(max_chars).collect()
}

/// What the model reads when an inner tool stopped the pipeline: the error,
/// then what the tool itself answered (a command's stderr, a server's
/// message). Called directly, the tool would have shown it; hidden behind
/// `tool_failed: …`, the model can only resend the same call. The CAUSE stays
/// the bare error: the journal and the repetition guard never carry tool output.
fn with_output(error: &PipelineError, output: Option<String>) -> String {
    match output {
        Some(output) => format!("{error}\n\nTool output:\n{}", bounded_output(&output)),
        None => error.to_string(),
    }
}

/// Head and tail of a long output: a command says what it ran first and why it
/// failed last.
fn bounded_output(output: &str) -> String {
    const HEAD: usize = 1_000;
    const TAIL: usize = 3_000;
    let total = output.chars().count();
    if total <= HEAD + TAIL {
        return output.to_owned();
    }
    let head: String = output.chars().take(HEAD).collect();
    let tail: String = output.chars().skip(total - TAIL).collect();
    format!(
        "{head}\n… [{} characters omitted] …\n{tail}",
        total - HEAD - TAIL
    )
}

fn projected(result: Value) -> Outcome {
    let text = result.to_string();
    if text.len() > DEFAULT_MAX_PROJECTION_BYTES {
        return Outcome::failed(
            "discovery projection too large; search a narrower query",
            "projection too large",
        );
    }
    Outcome::ok(text).with_structured(result)
}

/// What one `execute` call IS, whatever its spelling: the interpreted request,
/// or for a malformed one the (value-free) error it earns. `op:call`+`name`, a
/// bare `name`, `call`, `tool`, `arguments` for `args`, and one `steps` entry
/// all give the same key, so rewording a failing call does not reset the count.
fn request_key(arguments: &Value) -> String {
    match forms::parse(arguments) {
        Ok(request) => fingerprint(&request.canonical()),
        Err(message) => fingerprint(&json!({ "shape": message })),
    }
}

/// SHA-256 prefix of the arguments with object keys sorted, so that key order
/// never makes the same call look new.
fn fingerprint(arguments: &Value) -> String {
    fn canonical(value: &Value, out: &mut String) {
        match value {
            Value::Object(map) => {
                let mut keys: Vec<_> = map.keys().collect();
                keys.sort_unstable();
                out.push('{');
                for key in keys {
                    out.push_str(&Value::String(key.clone()).to_string());
                    out.push(':');
                    canonical(&map[key], out);
                    out.push(',');
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for item in items {
                    canonical(item, out);
                    out.push(',');
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut text = String::new();
    canonical(arguments, &mut text);
    Sha256::digest(text.as_bytes())
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The most frequent cause ending with `marker`, and how often it occurred.
fn repeated(causes: &[String], marker: &str) -> Option<(String, usize)> {
    causes
        .iter()
        .filter(|c| c.ends_with(marker))
        .map(|c| (c, causes.iter().filter(|other| *other == c).count()))
        .max_by_key(|(_, times)| *times)
        .map(|(c, times)| (c.trim_end_matches(marker).to_owned(), times))
}

fn interrupted_repeat(arguments: &Value, cause: &str, times: usize) -> Outcome {
    let tool = arguments
        .get("name")
        .or_else(|| arguments.get("call"))
        .or_else(|| arguments.get("tool"))
        .or_else(|| arguments.pointer("/steps/0/call"))
        .and_then(Value::as_str)
        .unwrap_or("tool_name");
    let text = format!(
        "execute_repeated: this exact call already failed {times} times in this run with the same error: {cause}. It was NOT run again; do not resend it. Read the parameters with execute {} and send a different call, or stop and tell the person what failed.",
        json!({"op":"describe","name":tool})
    );
    // The same reason every time (the caller seals the marker on it): a
    // further identical call ends the run.
    Outcome::invalid_arguments(text.clone(), text)
}

/// What the model reads when the person stops an execute. Only this text reaches
/// it, never the inner results: without the names, it would redo what is done, or
/// repeat an action that may already have happened.
fn stopped(done: &[String], cut: Option<&(String, String)>) -> String {
    let mut text = "execute cancelled by the person.".to_owned();
    if !done.is_empty() {
        text.push_str(&format!(" Done before the stop: {}.", done.join(", ")));
    }
    if let Some((tool, answer)) = cut {
        text.push_str(&format!(
            " Running at the stop: {tool}. It answered: {answer}"
        ));
    }
    text
}

struct ToolboxDispatcher<'a> {
    inner: &'a dyn Toolbox,
    executor: &'a dyn ToolExecutor,
    cancel: &'a Cancel,
    call_id: &'a str,
    next: Cell<usize>,
    interrupted: RefCell<Option<String>>,
    invalid: Cell<bool>,
    /// What the inner tool that stopped the pipeline answered, when it says
    /// more than its cause.
    output: RefCell<Option<String>>,
    /// The inner tools that answered, in order.
    done: RefCell<Vec<String>>,
    /// The inner tool the person's stop cut, and what it answered.
    cut: RefCell<Option<(String, String)>>,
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
        if let Some(reason) = reserved_reason(tool) {
            return Err(DispatchError::refused(format!(
                "{tool} is a reserved name, never a pipeline step: {reason}"
            )));
        }
        if specs
            .iter()
            .any(|s| s.name == tool && (self.keep.contains(&s.name) || (self.direct_filter)(s)))
        {
            return Err(DispatchError::refused(format!(
                "{tool} is outside the pipeline surface: it is a direct tool, call `{tool}` by its own name with the same arguments"
            )));
        }
        if !specs.iter().any(|s| s.name == tool && (self.filter)(s)) {
            return Err(DispatchError::refused(format!(
                "{tool} is outside the pipeline surface; find the exact name with execute {}",
                json!({"op":"search","query":tool})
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
        if outcome.refused.is_none() && outcome.failed.is_none() {
            self.done.borrow_mut().push(tool.to_owned());
        } else if self.cancel.is_cancelled() {
            *self.cut.borrow_mut() = Some((tool.to_owned(), outcome.text.clone()));
        }
        self.invalid.set(outcome.invalid_arguments);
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
        let said = |reason: &str| {
            let text = outcome.text.trim();
            (!text.is_empty() && text != reason.trim()).then(|| text.to_owned())
        };
        if let Some(reason) = outcome.refused {
            *self.output.borrow_mut() = said(&reason);
            return Err(DispatchError::refused(reason));
        }
        if let Some(reason) = outcome.failed {
            *self.output.borrow_mut() = said(&reason);
            return Err(DispatchError::failed(reason));
        }
        *self.output.borrow_mut() = None;
        Ok(outcome.structured.unwrap_or_else(|| {
            serde_json::from_str(&outcome.text).unwrap_or(Value::String(outcome.text))
        }))
    }
}

fn execute_spec() -> ToolSpec {
    let step = json!({"type":"object","properties":{
        "call":{"type":"string","description":"Tool name to call (also the operation applied by map)."},
        "args":{"type":"object"},"save":{"type":"string"},
        "map":{"type":"string"},"filter":{"type":"string"},"when":{"type":"object"},
        "select":{"type":"string"},"fields":{"type":"array","items":{"type":"string"},"description":"Field paths (an object {from,as} is also accepted)."},"count":{"type":"string"},
        "concat":{"type":"array","items":{"type":"string"},"description":"Paths such as $a, whose arrays are joined."},"template":{"type":"string"},
        "on_error":{"type":"string","enum":["stop","skip"]},
        "take":{"type":"integer"},"first":{"type":"boolean"}
    }});
    ToolSpec {
        name: EXECUTE.into(),
        description: concat!(
            "The ONLY way to use tools that are not in your tool list. Finding or describing one does not add it to the list: you still call it through execute. ",
            "1) find: {\"op\":\"search\",\"query\":\"words\"} 2) parameters: {\"op\":\"describe\",\"name\":\"tool_name\"} ",
            "3) call one tool: {\"op\":\"call\",\"name\":\"tool_name\",\"args\":{\"id\":\"42\"}} ",
            "or chain several: {\"op\":\"call\",\"steps\":[{\"call\":\"tool_name\",\"args\":{},\"save\":\"r\"},{\"select\":\"$r\",\"fields\":[\"id\"]}]}. ",
            "In steps (never in a single call) paths $name.field and $.field read earlier results; operations: call,map,filter,select,count,concat,template. ",
            "Only the final result returns; every inner call keeps its original permissions and journal. A pipeline cannot answer a human decision."
        )
        .into(),
        parameters: json!({"type":"object","properties":{
            "op":{"type":"string","enum":["search","describe","call"],"description":"search and describe discover; call runs `name` or `steps`."},
            "query":{"type":"string","description":"op=search: words to look for."},"limit":{"type":"integer","minimum":1,"maximum":50},
            "name":{"type":"string","description":"Exact tool name, for op=describe or op=call."},
            "args":{"type":"object","description":"op=call with name: that tool's arguments."},
            "steps":{"type":"array","items":step,"description":"op=call: a chain, instead of name/args."},
            "on_error":{"type":"string","enum":["stop","skip"],"description":"With steps only."}
        },"additionalProperties":false}),
        parallel_safe: false,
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
    fn cancel_deferred(&self, ticket: &str) {
        self.inner.cancel_deferred(ticket);
    }
    fn tool_timeout_ms(&self, call: &ToolCall) -> Option<u64> {
        if call.name == EXECUTE {
            Some(EXEC_TIMEOUT_MS)
        } else {
            self.inner.tool_timeout_ms(call)
        }
    }
    fn unknown_tool_hint(&self, call: &ToolCall) -> Option<String> {
        let specs = self.available().ok()?;
        if !specs.iter().any(|s| s.name == call.name) {
            return self.inner.unknown_tool_hint(call);
        }
        // Argument values are never quoted: this text is journaled.
        let args = if call.arguments.as_object().is_none_or(|o| o.is_empty()) {
            json!({})
        } else {
            json!("<the same args>")
        };
        Some(format!(
            "{} is not a direct tool, even once discovered. Send exactly: execute {}",
            call.name,
            json!({"op":"call","name":call.name,"args":args})
        ))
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
