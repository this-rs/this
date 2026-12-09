//! # EXEC — a pipeline that chains tool calls in ONE turn
//!
//! An agent pays for intermediate results re-read at every model turn. A pipeline
//! collapses several tool calls into one turn and returns only the projection:
//! the intermediate results never enter the transcript. This is not a claim about
//! a particular model's tokenizer, cache hit rate or measured generation speed.
//!
//! The interchange contract is ported from Project Orchestrator's EXEC evaluator
//! (`a64a13f64`, `9df6edfe8`, `67993134a`), not a new JavaScript execution engine.
//! The four JSON fixtures are copied unchanged from that implementation.
//!
//! ## What this module is
//!
//! Pure evaluation. No I/O, no clock, no store, no network: the tool calls go
//! through the injected [`Dispatcher`]. That is what makes it testable, and what
//! keeps the PO EXEC contract while running in the single-threaded native/wasm
//! harness. The shared fixtures in `tests/conformance/` lock that contract.
//!
//! ## The shape
//!
//! ```json
//! {"steps": [
//!   {"call": "code", "args": {"action": "search_project", "query": "retry"}, "save": "files"},
//!   {"map": "$files.hits", "call": "code",
//!    "args": {"action": "get_file_symbols", "file_path": "$.path"}, "save": "symbols"},
//!   {"filter": "$symbols", "when": {"contains": ["$.symbols[0].name", "retry"]}, "save": "kept"},
//!   {"select": "$kept", "fields": ["file_path", "symbols[0].name"]}
//! ]}
//! ```
//!
//! Each step has at most one primary operation (`map`, `filter`, `select`,
//! `count`, `concat`, `template`, `call`) plus the modifiers `save` (alias `let`),
//! `when` (skip the step when false), `on_error` (`stop` default, or `skip`),
//! `take` and `first` applied to the step's result.
//!
//! ## Paths
//!
//! A string that starts with `$` is a PATH, and is replaced by the value it
//! designates (`{"lit": …}` embeds a literal instead):
//! - `$`      → the current item inside `map`/`filter`, else the last value;
//! - `$.a.b[0]` → a field of that current value;
//! - `$files.hits` → a saved variable, then a field of it.
//!
//! ## Budgets
//!
//! Every limit is counted here and exceeded limits are TYPED errors, never a
//! silent truncation: a pipeline that cannot finish must say so.
//! Time and cancellation belong to the host executor: the pure evaluator has no
//! clock. Hard resource limits and a human decision cannot be swallowed by `skip`.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Most steps a pipeline may declare.
pub const DEFAULT_MAX_STEPS: usize = 64;
/// Most tool calls one execution may make.
pub const DEFAULT_MAX_CALLS: usize = 128;
/// Most bytes one execution may read from tools.
pub const DEFAULT_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Most items a `map` may iterate.
pub const DEFAULT_MAX_MAP_ITEMS: usize = 256;
/// Most bytes the projection itself may weigh. A pipeline that puts the corpus back
/// into the context has economised nothing; saying so beats a silent 100 KB answer.
pub const DEFAULT_MAX_PROJECTION_BYTES: usize = 32 * 1024;

/// The hard limits of one execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Budget {
    pub max_steps: usize,
    pub max_calls: usize,
    /// Cumulative tool-result bytes, and independently the maximum serialized
    /// materialized state/value. Derived templates cannot bypass the read cap.
    /// `Stats::bytes` remains tool-result bytes only, as in the PO contract.
    pub max_bytes: usize,
    pub max_map_items: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            max_steps: DEFAULT_MAX_STEPS,
            max_calls: DEFAULT_MAX_CALLS,
            max_bytes: DEFAULT_MAX_BYTES,
            max_map_items: DEFAULT_MAX_MAP_ITEMS,
        }
    }
}

/// What to do when a step fails.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OnError {
    /// Abort the whole execution (default): a refusal must not be swallowed.
    #[default]
    Stop,
    /// Record the failure in the projection and continue.
    Skip,
}

/// A whole execution.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pipeline {
    pub steps: Vec<Step>,
    /// Default `on_error` for the steps that do not set their own.
    #[serde(default)]
    pub on_error: Option<OnError>,
}

/// One field of a projection: `"a.b"`, or `{"from": "a.b", "as": "c"}`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum FieldSpec {
    Path(String),
    Named {
        from: String,
        #[serde(default, rename = "as")]
        alias: Option<String>,
    },
}

/// One step. Exactly one primary operation may be set.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// Save the step's result under a name (`let` is an accepted alias).
    #[serde(default, alias = "let")]
    pub save: Option<String>,
    /// Skip the step when this predicate is false.
    #[serde(default)]
    pub when: Option<Value>,
    /// Override the pipeline's `on_error` for this step.
    #[serde(default)]
    pub on_error: Option<OnError>,
    /// Keep only the first N elements of the result.
    #[serde(default)]
    pub take: Option<usize>,
    /// Keep only the first element of the result.
    #[serde(default)]
    pub first: Option<bool>,

    // ── primary operations ───────────────────────────────────────────────
    /// Call one tool with these arguments.
    #[serde(default)]
    pub call: Option<String>,
    /// Arguments of `call` (paths are resolved, `{"lit": …}` is literal).
    #[serde(default)]
    pub args: Option<Value>,
    /// Fan out: resolve this path to an array and apply `call` to each element.
    #[serde(default)]
    pub map: Option<String>,
    /// Keep the elements of this array for which `when` holds.
    #[serde(default)]
    pub filter: Option<String>,
    /// Project `fields` out of this value (a path, or the current value).
    #[serde(default)]
    pub select: Option<String>,
    /// Fields of a projection.
    #[serde(default)]
    pub fields: Option<Vec<FieldSpec>>,
    /// Length of the value at this path.
    #[serde(default)]
    pub count: Option<String>,
    /// Concatenate these values (arrays merged, scalars appended).
    #[serde(default)]
    pub concat: Option<Vec<Value>>,
    /// Render `{{path}}` placeholders.
    #[serde(default)]
    pub template: Option<String>,
}

impl Step {
    /// The primary operation, with the ambiguity and the missing operand checked.
    fn op(&self, index: usize) -> Result<Op, PipelineError> {
        let mut ops = Vec::new();
        if self.map.is_some() {
            ops.push("map");
        }
        if self.filter.is_some() {
            ops.push("filter");
        }
        if self.select.is_some() {
            ops.push("select");
        }
        if self.count.is_some() {
            ops.push("count");
        }
        if self.concat.is_some() {
            ops.push("concat");
        }
        if self.template.is_some() {
            ops.push("template");
        }
        // `call` is the operand of `map`, so it only counts as a primary op alone.
        if self.call.is_some() && self.map.is_none() {
            ops.push("call");
        }
        match ops.len() {
            0 => Err(PipelineError::MissingOp(index)),
            1 => {
                if self.map.is_some() && self.call.is_none() {
                    return Err(PipelineError::BadStep {
                        step: index,
                        why: "map needs a `call` to apply to each element".into(),
                    });
                }
                if self.filter.is_some() && self.when.is_none() {
                    return Err(PipelineError::BadStep {
                        step: index,
                        why: "filter needs a `when` predicate".into(),
                    });
                }
                if self.fields.is_some() && self.select.is_none() {
                    return Err(PipelineError::BadStep {
                        step: index,
                        why: "fields requires a `select` operation".into(),
                    });
                }
                Ok(match ops[0] {
                    "map" => Op::Map,
                    "filter" => Op::Filter,
                    "select" => Op::Select,
                    "count" => Op::Count,
                    "concat" => Op::Concat,
                    "template" => Op::Template,
                    _ => Op::Call,
                })
            }
            _ => Err(PipelineError::AmbiguousOp {
                step: index,
                ops: ops.iter().map(|s| s.to_string()).collect(),
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Call,
    Map,
    Filter,
    Select,
    Count,
    Concat,
    Template,
}

/// A tool call the pipeline wants to make, and what the dispatcher may refuse.
#[derive(Debug, Clone)]
pub struct DispatchError {
    pub reason: String,
    /// The call was refused by a rule (profile, deny-list): it must not be retried
    /// as if it had merely failed.
    pub refused: bool,
    /// The call needs a human decision. A pipeline can never answer one.
    pub needs_human: bool,
}

impl DispatchError {
    pub fn failed(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            refused: false,
            needs_human: false,
        }
    }
    pub fn refused(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            refused: true,
            needs_human: false,
        }
    }
    pub fn needs_human(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            refused: true,
            needs_human: true,
        }
    }
}

/// Everything the pipeline needs from the outside world.
///
/// Futures are deliberately `?Send`: the harness also runs on a single-threaded
/// wasm page, with `Rc` toolboxes. The shared fixtures preserve the PO semantics;
/// the runtime bounds do not belong to the interchange contract.
#[async_trait::async_trait(?Send)]
pub trait Dispatcher {
    async fn call(&self, tool: &str, args: Value) -> Result<Value, DispatchError>;
}

/// Why an execution stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineError {
    Empty,
    MissingOp(usize),
    AmbiguousOp {
        step: usize,
        ops: Vec<String>,
    },
    BadStep {
        step: usize,
        why: String,
    },
    BadPath {
        path: String,
        why: String,
    },
    UnknownVariable {
        name: String,
    },
    NotAnArray {
        step: usize,
        got: &'static str,
    },
    Budget {
        what: &'static str,
        limit: usize,
    },
    ProjectionTooLarge {
        bytes: usize,
        limit: usize,
    },
    Dispatch {
        step: usize,
        tool: String,
        reason: String,
    },
    NeedsHuman {
        step: usize,
        tool: String,
        reason: String,
    },
    Refused {
        step: usize,
        tool: String,
        reason: String,
    },
}

impl fmt::Display for PipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "empty_pipeline: a pipeline needs at least one step"),
            Self::MissingOp(i) => write!(
                f,
                "missing_op: step {i} has no operation (one of map, filter, select, count, concat, template, call)"
            ),
            Self::AmbiguousOp { step, ops } => write!(
                f,
                "ambiguous_op: step {step} sets {} operations ({}); exactly one is allowed",
                ops.len(),
                ops.join(", ")
            ),
            Self::BadStep { step, why } => write!(f, "bad_step: step {step}: {why}"),
            Self::BadPath { path, why } => write!(f, "bad_path: {path:?}: {why}"),
            Self::UnknownVariable { name } => write!(f, "unknown_variable: no step saved {name:?}"),
            Self::NotAnArray { step, got } => {
                write!(f, "not_an_array: step {step} expected an array, got {got}")
            }
            Self::Budget { what, limit } => {
                write!(f, "budget_exceeded: {what} over the limit of {limit}")
            }
            Self::ProjectionTooLarge { bytes, limit } => write!(
                f,
                "projection_too_large: {bytes} bytes for a limit of {limit} — this pipeline \
                 returns the corpus it was supposed to filter. Select fewer fields (or one \
                 element), or read a single artifact back by slice"
            ),
            Self::Dispatch { step, tool, reason } => {
                write!(f, "tool_failed: step {step}, {tool}: {reason}")
            }
            Self::NeedsHuman { step, tool, reason } => write!(
                f,
                "needs_a_human: step {step}, {tool}: {reason} — a pipeline cannot answer a \
                 human decision; run this call directly"
            ),
            Self::Refused { step, tool, reason } => {
                write!(f, "tool_refused: step {step}, {tool}: {reason}")
            }
        }
    }
}

impl std::error::Error for PipelineError {}

impl PipelineError {
    /// A continuation policy is not permission to exceed a hard limit or to
    /// answer a person's decision. These errors stop even under `skip`.
    pub(super) fn terminal(&self) -> bool {
        matches!(self, Self::Budget { .. } | Self::NeedsHuman { .. })
    }
}

/// What one execution actually did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    pub steps: usize,
    pub calls: usize,
    pub bytes: usize,
    /// Steps that did not run: a false `when`, or a failure under `on_error: skip`.
    pub skipped: Vec<Value>,
}

/// The result of a pipeline: the projection, and what it cost.
#[derive(Debug, Clone, PartialEq)]
pub struct Projection {
    pub value: Value,
    pub stats: Stats,
}

impl Projection {
    /// The projection, REFUSED when it is too large.
    ///
    /// The point of the tool is that what comes back is small; a projection that
    /// weighs as much as the results it replaced is a pipeline that did not project,
    /// and the executor says so instead of paying the bytes.
    pub fn to_json_bounded(&self, max_bytes: usize) -> Result<Value, PipelineError> {
        let out = self.to_json();
        let size = serde_json::to_vec(&out).map(|b| b.len()).unwrap_or(0);
        if size > max_bytes {
            return Err(PipelineError::ProjectionTooLarge {
                bytes: size,
                limit: max_bytes,
            });
        }
        Ok(out)
    }

    /// The projection plus a bounded account of what stayed out of it.
    pub fn to_json(&self) -> Value {
        let mut out = json!({
            "result": self.value,
            "kept_out": {
                "calls": self.stats.calls,
                "bytes_read": self.stats.bytes,
                "steps": self.stats.steps,
            },
        });
        if !self.stats.skipped.is_empty() {
            out["kept_out"]["skipped"] = Value::Array(self.stats.skipped.clone());
        }
        out
    }
}

mod brief;
mod discovery;
mod forms;
mod ops;
mod path;
mod size;
pub mod toolbox;

pub use brief::tool_reference;
pub use ops::run;
pub use toolbox::{ExecMode, ExecToolbox, ExecToolboxError, MAX_IDENTICAL_FAILURES};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A dispatcher that answers by tool name and remembers how it was called.
    struct Stub {
        calls: Arc<AtomicUsize>,
    }

    #[async_trait::async_trait(?Send)]
    impl Dispatcher for Stub {
        async fn call(&self, tool: &str, args: Value) -> Result<Value, DispatchError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match tool {
                "search" => Ok(json!({"hits": [{"path": "a.rs"}, {"path": "b.rs"}]})),
                "symbols" => Ok(json!({
                    "file_path": args.get("file_path").cloned().unwrap_or(Value::Null),
                    "symbols": [{"name": "retry_once"}],
                })),
                "big" => Ok(json!({"blob": "x".repeat(64 * 1024)})),
                "corpus" => Ok(json!((0..20).map(|i| json!({"i": i})).collect::<Vec<_>>())),
                "huge" => Ok(json!({
                    "i": args.get("i").cloned().unwrap_or(Value::Null),
                    "blob": "x".repeat(100 * 1024),
                })),
                "fail" => Err(DispatchError::failed("downstream is broken")),
                "refuse" => Err(DispatchError::refused("not in the read-only profile")),
                "human" => Err(DispatchError::needs_human("this call needs an approval")),
                _ => Ok(args),
            }
        }
    }

    fn stub() -> (Stub, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        (
            Stub {
                calls: Arc::clone(&calls),
            },
            calls,
        )
    }

    fn pipeline(steps: Value) -> Pipeline {
        serde_json::from_value(json!({ "steps": steps })).expect("pipeline parses")
    }

    #[test]
    fn a_call_is_saved_and_the_last_value_is_the_projection() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([
                {"call": "echo", "args": {"n": 1}, "save": "one"},
                {"call": "echo", "args": {"from": "$one", "n": 2}}
            ]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            assert_eq!(out.value, json!({"from": {"n": 1}, "n": 2}));
            assert_eq!(out.stats.calls, 2);
        });
    }

    #[test]
    fn map_fans_out_and_interpolates_the_current_item() {
        futures::executor::block_on(async {
            let (d, calls) = stub();
            let p = pipeline(json!([
                {"call": "search", "args": {}, "save": "files"},
                {"map": "$files.hits", "call": "symbols",
                 "args": {"action": "symbols", "file_path": "$.path"}, "save": "symbols"},
                {"count": "$symbols"}
            ]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            assert_eq!(out.value, json!(2));
            assert_eq!(calls.load(Ordering::SeqCst), 3);
            assert_eq!(out.stats.calls, 3);
        });
    }

    #[test]
    fn filter_keeps_only_the_matching_items() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([
                {"call": "search", "args": {}, "save": "files"},
                {"filter": "$files.hits", "when": {"starts_with": ["$.path", "b"]}, "save": "kept"},
                {"select": "$kept", "fields": ["path"]}
            ]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            assert_eq!(out.value, json!([{"path": "b.rs"}]));
        });
    }

    #[test]
    fn select_projects_a_single_object_and_a_missing_field_becomes_null() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([{"call": "search", "args": {}, "save": "files"},
            {"select": "$files", "fields": ["hits", "nope"]}]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            assert_eq!(
                out.value,
                json!({"hits": [{"path": "a.rs"}, {"path": "b.rs"}], "nope": null})
            );
        });
    }

    /// Projection that guesses every field wrong: not a shape with holes, a wrong guess.
    /// The error names the element's keys (never its values) so the next try is right.
    #[test]
    fn a_projection_with_no_existing_field_fails_and_names_the_keys() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([{"call": "search", "args": {}, "save": "files"},
            {"select": "$files", "fields": ["plans", "items"]}]));
            let err = run(&p, &d, &Budget::default()).await.unwrap_err();
            let text = err.to_string();
            assert!(matches!(err, PipelineError::BadPath { .. }), "{text}");
            assert!(text.contains("keys: hits"), "{text}");
            assert!(!text.contains("a.rs"), "never a value: {text}");
        });
    }

    #[test]
    fn a_missing_key_names_what_is_there_without_values() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let err = run(
                &pipeline(json!([{"call": "search", "args": {}, "save": "f"},
                {"call": "echo", "args": {"x": "$f.items"}}])),
                &d,
                &Budget::default(),
            )
            .await
            .unwrap_err();
            let text = err.to_string();
            assert!(text.contains("found an object with keys: hits"), "{text}");
            let err = run(
                &pipeline(json!([{"call": "search", "args": {}, "save": "f"},
                {"call": "echo", "args": {"x": "$f.hits.path"}}])),
                &d,
                &Budget::default(),
            )
            .await
            .unwrap_err();
            let text = err.to_string();
            assert!(text.contains("an array of 2 item(s)"), "{text}");
            assert!(text.contains("keys: path"), "{text}");
            assert!(!text.contains("a.rs"), "never a value: {text}");
        });
    }

    #[test]
    fn named_field_specs_rename() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([{"call": "search", "args": {}, "save": "f"},
            {"select": "$f.hits[0]", "fields": [{"from": "path", "as": "file"}]}]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            assert_eq!(out.value, json!({"file": "a.rs"}));
        });
    }

    #[test]
    fn template_renders_paths() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([{"call": "echo", "args": {"a": "x"}, "save": "v"},
            {"template": "value={{$v.a}} literal={{nope}} {{$v.a}}"},
            {"concat": ["before", "$v" ]}]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            assert_eq!(out.value, json!(["before", {"a": "x"}]));
        });
    }

    #[test]
    fn the_template_step_alone_renders() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([{"call": "echo", "args": {"a": "x"}, "save": "v"},
            {"template": "got {{$v.a}}"} ]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            assert_eq!(out.value, json!("got x"));
        });
    }

    #[test]
    fn a_false_when_guard_skips_the_step_and_says_so() {
        futures::executor::block_on(async {
            let (d, calls) = stub();
            let p = pipeline(json!([{"call": "echo", "args": {}, "when": {"eq": [1, 2]}}]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            assert_eq!(calls.load(Ordering::SeqCst), 0);
            assert_eq!(out.stats.skipped.len(), 1);
            assert_eq!(out.stats.skipped[0]["reason"], "when");
        });
    }

    #[test]
    fn on_error_skip_records_the_failure_instead_of_losing_it() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([
                {"call": "fail", "on_error": "skip", "save": "never"},
                {"call": "echo", "args": {"ok": true}}
            ]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            assert_eq!(out.value, json!({"ok": true}));
            assert_eq!(out.stats.skipped.len(), 1);
            assert!(
                out.stats.skipped[0]["error"]
                    .as_str()
                    .unwrap()
                    .contains("tool_failed")
            );
            assert!(out.to_json()["kept_out"]["skipped"].is_array());
        });
    }

    #[test]
    fn a_failure_stops_by_default() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([{"call": "fail"}, {"call": "echo"}]));
            let err = run(&p, &d, &Budget::default()).await.unwrap_err();
            assert!(matches!(err, PipelineError::Dispatch { step: 0, .. }));
            assert!(err.to_string().contains("tool_failed"));
        });
    }

    #[test]
    fn a_refusal_and_a_human_decision_keep_their_kind() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let refused = pipeline(json!([{"call": "refuse"}]));
            let err = run(&refused, &d, &Budget::default()).await.unwrap_err();
            assert!(matches!(err, PipelineError::Refused { .. }));
            assert!(err.to_string().starts_with("tool_refused:"));

            let human = pipeline(json!([{"call": "human"}]));
            let err = run(&human, &d, &Budget::default()).await.unwrap_err();
            assert!(matches!(err, PipelineError::NeedsHuman { .. }));
            assert!(err.to_string().starts_with("needs_a_human:"));
            assert!(err.to_string().contains("run this call directly"));
        });
    }

    #[test]
    fn the_four_budgets_are_typed_errors() {
        futures::executor::block_on(async {
            let (d, _) = stub();

            let too_long = pipeline(json!([
                {"call": "echo"}, {"call": "echo"}, {"call": "echo"}
            ]));
            let narrow = Budget {
                max_steps: 2,
                ..Budget::default()
            };
            assert!(matches!(
                run(&too_long, &d, &narrow).await.unwrap_err(),
                PipelineError::Budget { what: "steps", .. }
            ));

            let many = pipeline(json!([{"call": "search", "args": {}, "save": "f"},
            {"map": "$f.hits", "call": "symbols", "args": {"file_path": "$.path"}}]));
            let narrow = Budget {
                max_calls: 2,
                ..Budget::default()
            };
            assert!(matches!(
                run(&many, &d, &narrow).await.unwrap_err(),
                PipelineError::Budget {
                    what: "tool calls",
                    ..
                }
            ));

            let big = pipeline(json!([{"call": "big"}]));
            let narrow = Budget {
                max_bytes: 1024,
                ..Budget::default()
            };
            assert!(matches!(
                run(&big, &d, &narrow).await.unwrap_err(),
                PipelineError::Budget {
                    what: "bytes read",
                    ..
                }
            ));

            let wide = pipeline(json!([{"call": "search", "args": {}, "save": "f"},
            {"map": "$f.hits", "call": "symbols", "args": {"file_path": "$.path"}}]));
            let narrow = Budget {
                max_map_items: 1,
                ..Budget::default()
            };
            assert!(matches!(
                run(&wide, &d, &narrow).await.unwrap_err(),
                PipelineError::Budget {
                    what: "map items",
                    ..
                }
            ));
        });
    }

    #[test]
    fn a_typo_is_refused_before_the_first_call() {
        futures::executor::block_on(async {
            let (d, calls) = stub();
            let p = pipeline(json!([
                {"call": "echo"},
                {"filter": "$x", "select": "$y", "when": {"eq": [1, 1]}}
            ]));
            let err = run(&p, &d, &Budget::default()).await.unwrap_err();
            assert!(matches!(err, PipelineError::AmbiguousOp { step: 1, .. }));
            assert_eq!(calls.load(Ordering::SeqCst), 0, "no call before validation");
        });
    }

    #[test]
    fn an_empty_step_and_an_unknown_variable_are_named() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let err = run(
                &pipeline(json!([{"save": "nothing"}])),
                &d,
                &Budget::default(),
            )
            .await
            .unwrap_err();
            assert!(matches!(err, PipelineError::MissingOp(0)));

            let err = run(
                &pipeline(json!([{"call": "echo", "args": {"v": "$ghost"}}])),
                &d,
                &Budget::default(),
            )
            .await
            .unwrap_err();
            assert_eq!(
                err,
                PipelineError::UnknownVariable {
                    name: "ghost".into()
                }
            );
            assert!(err.to_string().contains("unknown_variable"));
        });
    }

    #[test]
    fn an_empty_pipeline_is_refused() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p: Pipeline = serde_json::from_value(json!({"steps": []})).unwrap();
            assert_eq!(
                run(&p, &d, &Budget::default()).await.unwrap_err(),
                PipelineError::Empty
            );
        });
    }

    #[test]
    fn lit_embeds_a_literal_that_starts_with_a_dollar() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([{"call": "echo", "args": {"raw": {"lit": "$not-a-path"}}}]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            assert_eq!(out.value, json!({"raw": "$not-a-path"}));
        });
    }

    #[test]
    fn take_and_first_bound_the_result() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([{"call": "search", "args": {}, "save": "f"},
            {"select": "$f.hits", "take": 1},
            {"select": "$f.hits", "first": true}]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            assert_eq!(out.value, json!({"path": "a.rs"}));
        });
    }

    #[test]
    fn paths_index_into_arrays() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([{"call": "search", "args": {}, "save": "f"},
            {"call": "echo", "args": {"second": "$f.hits[1].path"}}]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            assert_eq!(out.value, json!({"second": "b.rs"}));
        });
    }

    #[test]
    fn a_missing_index_names_the_path() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let err = run(
                &pipeline(json!([{"call": "search", "args": {}, "save": "f"},
                {"call": "echo", "args": {"x": "$f.hits[9]"}}])),
                &d,
                &Budget::default(),
            )
            .await
            .unwrap_err();
            assert!(matches!(err, PipelineError::BadPath { .. }));
            assert!(err.to_string().contains("hits[9]"));
        });
    }

    /// EXEC-5 (a): twenty results of 100 KB, and what comes back is under 4 KB.
    /// This is the whole claim of the tool, measured on the executor itself.
    #[test]
    fn a_fanout_of_twenty_hundred_kilobyte_results_projects_to_under_four_kilobytes() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([
                {"call": "corpus", "args": {}, "save": "c"},
                {"map": "$c", "call": "huge", "args": {"i": "$.i"}, "save": "rows"},
                {"filter": "$rows", "when": {"lt": ["$.i", 3]}, "save": "kept"},
                {"select": "$kept", "fields": ["i"]}
            ]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            let bytes = serde_json::to_vec(&out.value).unwrap().len();
            println!(
                "fan-out: {} octets lus côté serveur, projection de {} octets",
                out.stats.bytes, bytes
            );
            assert!(
                out.stats.bytes >= 20 * 100 * 1024,
                "the server really read the corpus: {}",
                out.stats.bytes
            );
            assert!(
                bytes <= 4 * 1024,
                "the projection must stay under 4 KiB: {bytes}"
            );
            assert_eq!(out.value, json!([{"i": 0}, {"i": 1}, {"i": 2}]));
        });
    }

    /// EXEC-5 (b): selecting a huge field on purpose is REFUSED by name, with the way
    /// out. A 100 KB answer would be the tool paying what it exists to avoid.
    #[test]
    fn a_projection_over_the_limit_is_a_named_error() {
        futures::executor::block_on(async {
            let (d, _) = stub();
            let p = pipeline(json!([{"call": "huge", "args": {"i": 1}}]));
            let out = run(&p, &d, &Budget::default()).await.unwrap();
            let err = out
                .to_json_bounded(DEFAULT_MAX_PROJECTION_BYTES)
                .unwrap_err();
            assert!(
                matches!(err, PipelineError::ProjectionTooLarge { .. }),
                "{err:?}"
            );
            let text = err.to_string();
            assert!(text.starts_with("projection_too_large:"), "{text}");
            assert!(
                text.contains("Select fewer fields"),
                "it names the way out: {text}"
            );

            // …and a small projection passes the same bound.
            let small = pipeline(json!([{"call": "echo", "args": {"a": 1}}]));
            let out = run(&small, &d, &Budget::default()).await.unwrap();
            assert!(out.to_json_bounded(DEFAULT_MAX_PROJECTION_BYTES).is_ok());
        });
    }

    #[test]
    fn the_pipeline_shape_rejects_unknown_keys() {
        let err = serde_json::from_value::<Pipeline>(json!({"steps": [], "typo": 1})).unwrap_err();
        assert!(err.to_string().contains("unknown field"));
        let err =
            serde_json::from_value::<Pipeline>(json!({"steps": [{"clal": "x"}]})).unwrap_err();
        assert!(err.to_string().contains("unknown field"));
    }
}
