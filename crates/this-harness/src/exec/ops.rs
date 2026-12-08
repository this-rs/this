//! Predicate evaluation, operations and bounded execution. No I/O or clock.

use super::path::{Frame, interp, resolve, try_resolve};
use super::size::{add, checked};
use super::{
    Budget, Dispatcher, FieldSpec, OnError, Op, Pipeline, PipelineError, Projection, Stats, Step,
};
use serde_json::{Value, json};
use std::collections::HashMap;

// ── predicates ───────────────────────────────────────────────────────────

fn truthy(predicate: &Value, frame: &Frame) -> Result<bool, PipelineError> {
    match predicate {
        Value::Bool(b) => Ok(*b),
        Value::Object(map) if map.len() == 1 => {
            let (op, arg) = map.iter().next().expect("len checked");
            let pair = |arg: &Value| -> Result<(Value, Value), PipelineError> {
                let arr = arg.as_array().ok_or_else(|| PipelineError::BadStep {
                    step: usize::MAX,
                    why: format!("{op} takes an array of two operands"),
                })?;
                if arr.len() != 2 {
                    return Err(PipelineError::BadStep {
                        step: usize::MAX,
                        why: format!("{op} takes exactly two operands"),
                    });
                }
                Ok((interp(&arr[0], frame)?, interp(&arr[1], frame)?))
            };
            match op.as_str() {
                "eq" => {
                    let (a, b) = pair(arg)?;
                    Ok(a == b)
                }
                "ne" => {
                    let (a, b) = pair(arg)?;
                    Ok(a != b)
                }
                "gt" | "lt" | "ge" | "le" => {
                    let (a, b) = pair(arg)?;
                    let ord = compare(&a, &b).ok_or_else(|| PipelineError::BadStep {
                        step: usize::MAX,
                        why: format!("{op} cannot compare {a} with {b}"),
                    })?;
                    Ok(match op.as_str() {
                        "gt" => ord.is_gt(),
                        "lt" => ord.is_lt(),
                        "ge" => ord.is_ge(),
                        _ => ord.is_le(),
                    })
                }
                "contains" => {
                    let (hay, needle) = pair(arg)?;
                    Ok(match hay {
                        Value::String(s) => match needle {
                            Value::String(n) => s.contains(&n),
                            other => s.contains(&other.to_string()),
                        },
                        Value::Array(items) => items.contains(&needle),
                        Value::Object(map) => match needle.as_str() {
                            Some(k) => map.contains_key(k),
                            None => false,
                        },
                        _ => false,
                    })
                }
                "starts_with" | "ends_with" => {
                    let (hay, needle) = pair(arg)?;
                    let (Value::String(h), Value::String(n)) = (hay, needle) else {
                        return Ok(false);
                    };
                    Ok(if op == "starts_with" {
                        h.starts_with(&n)
                    } else {
                        h.ends_with(&n)
                    })
                }
                "exists" => {
                    let path = arg.as_str().ok_or_else(|| PipelineError::BadStep {
                        step: usize::MAX,
                        why: "exists takes a path".into(),
                    })?;
                    Ok(try_resolve(path, frame)?.is_some())
                }
                "empty" => {
                    let v = interp(arg, frame)?;
                    Ok(match v {
                        Value::Null => true,
                        Value::String(s) => s.is_empty(),
                        Value::Array(a) => a.is_empty(),
                        Value::Object(m) => m.is_empty(),
                        _ => false,
                    })
                }
                "not" => Ok(!truthy(arg, frame)?),
                "and" | "or" => {
                    let arr = arg.as_array().ok_or_else(|| PipelineError::BadStep {
                        step: usize::MAX,
                        why: format!("{op} takes an array of predicates"),
                    })?;
                    let mut acc = op == "and";
                    for p in arr {
                        let v = truthy(p, frame)?;
                        if op == "and" {
                            acc &= v;
                            if !acc {
                                break;
                            }
                        } else {
                            acc |= v;
                            if acc {
                                break;
                            }
                        }
                    }
                    Ok(acc)
                }
                other => Err(PipelineError::BadStep {
                    step: usize::MAX,
                    why: format!("unknown predicate {other:?}"),
                }),
            }
        }
        other => Err(PipelineError::BadStep {
            step: usize::MAX,
            why: format!("a predicate is an object with one operator, got {other}"),
        }),
    }
}

fn compare(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => x.partial_cmp(&y),
        _ => match (a.as_str(), b.as_str()) {
            (Some(x), Some(y)) => Some(x.cmp(y)),
            _ => None,
        },
    }
}

// ── execution ────────────────────────────────────────────────────────────

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// The budget counters and the way out to the tools, for one execution.
struct RunCtx<'a> {
    dispatcher: &'a dyn Dispatcher,
    budget: Budget,
    calls: usize,
    bytes: usize,
}

impl RunCtx<'_> {
    async fn call(&mut self, step: usize, tool: &str, args: Value) -> Result<Value, PipelineError> {
        if self.calls >= self.budget.max_calls {
            return Err(PipelineError::Budget {
                what: "tool calls",
                limit: self.budget.max_calls,
            });
        }
        self.calls += 1;
        let out = self.dispatcher.call(tool, args).await.map_err(|e| {
            let tool = tool.to_string();
            if e.needs_human {
                PipelineError::NeedsHuman {
                    step,
                    tool,
                    reason: e.reason,
                }
            } else if e.refused {
                PipelineError::Refused {
                    step,
                    tool,
                    reason: e.reason,
                }
            } else {
                PipelineError::Dispatch {
                    step,
                    tool,
                    reason: e.reason,
                }
            }
        })?;
        self.bytes = self.bytes.saturating_add(checked(&out, usize::MAX)?);
        if self.bytes > self.budget.max_bytes {
            return Err(PipelineError::Budget {
                what: "bytes read",
                limit: self.budget.max_bytes,
            });
        }
        Ok(out)
    }
}

/// Run a pipeline. Every limit is checked here; every refusal is propagated with
/// its kind (`needs_a_human`, `refused`, `failed`), never turned into a value.
pub async fn run(
    pipeline: &Pipeline,
    dispatcher: &dyn Dispatcher,
    budget: &Budget,
) -> Result<Projection, PipelineError> {
    if pipeline.steps.is_empty() {
        return Err(PipelineError::Empty);
    }
    if pipeline.steps.len() > budget.max_steps {
        return Err(PipelineError::Budget {
            what: "steps",
            limit: budget.max_steps,
        });
    }

    let policy = |step: &Step| step.on_error.or(pipeline.on_error).unwrap_or_default();

    // Validate the whole pipeline BEFORE the first call: a typo in step 5 must not
    // cost five tool calls.
    for (index, step) in pipeline.steps.iter().enumerate() {
        step.op(index)?;
    }
    // Validate before cloning user-provided literals or evaluating derived data.
    checked(pipeline, budget.max_bytes)?;

    let mut ctx = RunCtx {
        dispatcher,
        budget: *budget,
        calls: 0,
        bytes: 0,
    };
    let mut frame = Frame {
        vars: HashMap::new(),
        item: None,
        last: Value::Null,
        size_limit: budget.max_bytes,
    };
    let mut skipped = Vec::new();
    let mut skipped_size = 2;

    for (index, step) in pipeline.steps.iter().enumerate() {
        // A `filter` step takes `when` as its predicate, not as a guard.
        let is_filter = step.op(index)? == Op::Filter;
        if !is_filter
            && let Some(guard) = &step.when
            && !truthy(guard, &frame)?
        {
            push_bounded(
                &mut skipped,
                &mut skipped_size,
                json!({"step": index, "reason": "when"}),
                budget.max_bytes,
            )?;
            continue;
        }
        let outcome = exec_step(index, step, &frame, &mut ctx, policy(step)).await;
        match outcome {
            Ok(value) => {
                // Check the prospective saved state BEFORE duplicating value for
                // an alias. References avoid cloning the old state just to size it.
                let mut vars: HashMap<&str, &Value> =
                    frame.vars.iter().map(|(k, v)| (k.as_str(), v)).collect();
                if let Some(name) = &step.save {
                    vars.insert(name, &value);
                }
                checked(&(&vars, &value, &skipped), budget.max_bytes)?;
                if let Some(name) = &step.save {
                    frame.vars.insert(name.clone(), value.clone());
                }
                frame.item = None;
                frame.last = value;
            }
            Err(error) if error.terminal() => return Err(error),
            Err(error) => match policy(step) {
                OnError::Stop => return Err(error),
                OnError::Skip => push_bounded(
                    &mut skipped,
                    &mut skipped_size,
                    json!({"step": index, "error": error.to_string()}),
                    budget.max_bytes,
                )?,
            },
        }
    }

    Ok(Projection {
        value: frame.last,
        stats: Stats {
            steps: pipeline.steps.len(),
            calls: ctx.calls,
            bytes: ctx.bytes,
            skipped,
        },
    })
}

async fn exec_step(
    index: usize,
    step: &Step,
    frame: &Frame,
    ctx: &mut RunCtx<'_>,
    policy: OnError,
) -> Result<Value, PipelineError> {
    let value = match step.op(index)? {
        Op::Call => {
            let tool = step
                .call
                .as_deref()
                .ok_or(PipelineError::MissingOp(index))?;
            let args = interp(step.args.as_ref().unwrap_or(&Value::Null), frame)?;
            ctx.call(index, tool, args).await?
        }
        Op::Map => {
            let path = step.map.as_deref().ok_or(PipelineError::MissingOp(index))?;
            let tool = step.call.as_deref().ok_or(PipelineError::BadStep {
                step: index,
                why: "map needs a `call` to apply to each element".into(),
            })?;
            let list = resolve(path, frame)?;
            let items = list.as_array().ok_or(PipelineError::NotAnArray {
                step: index,
                got: kind(&list),
            })?;
            if items.len() > ctx.budget.max_map_items {
                return Err(PipelineError::Budget {
                    what: "map items",
                    limit: ctx.budget.max_map_items,
                });
            }
            let items = items.clone();
            let mut out = Vec::with_capacity(items.len());
            let mut size = 2;
            for item in items {
                let mut scoped = frame.clone();
                scoped.item = Some(item);
                let args = interp(step.args.as_ref().unwrap_or(&Value::Null), &scoped)?;
                match ctx.call(index, tool, args).await {
                    Ok(v) => push_bounded(&mut out, &mut size, v, frame.size_limit)?,
                    Err(error) if error.terminal() => return Err(error),
                    Err(error) => match policy {
                        OnError::Stop => return Err(error),
                        OnError::Skip => push_bounded(
                            &mut out,
                            &mut size,
                            json!({"error": error.to_string()}),
                            frame.size_limit,
                        )?,
                    },
                }
            }
            Value::Array(out)
        }
        Op::Filter => {
            let path = step
                .filter
                .as_deref()
                .ok_or(PipelineError::MissingOp(index))?;
            let predicate = step.when.as_ref().ok_or(PipelineError::BadStep {
                step: index,
                why: "filter needs a `when` predicate (it is the predicate, not a guard)".into(),
            })?;
            let list = resolve(path, frame)?;
            let items = list.as_array().ok_or(PipelineError::NotAnArray {
                step: index,
                got: kind(&list),
            })?;
            if items.len() > ctx.budget.max_map_items {
                return Err(PipelineError::Budget {
                    what: "map items",
                    limit: ctx.budget.max_map_items,
                });
            }
            let mut out = Vec::new();
            let mut size = 2;
            for item in items.clone() {
                let mut scoped = frame.clone();
                scoped.item = Some(item.clone());
                if truthy(predicate, &scoped)? {
                    push_bounded(&mut out, &mut size, item, frame.size_limit)?;
                }
            }
            Value::Array(out)
        }
        Op::Select => {
            let target = match &step.select {
                Some(path) => resolve(path, frame)?,
                None => frame.current().clone(),
            };
            let fields = step.fields.clone().unwrap_or_default();
            match &target {
                Value::Array(items) => {
                    let mut out = Vec::with_capacity(items.len());
                    let mut size = 2;
                    for item in items {
                        push_bounded(
                            &mut out,
                            &mut size,
                            project(item, &fields, frame)?,
                            frame.size_limit,
                        )?;
                    }
                    Value::Array(out)
                }
                other => project(other, &fields, frame)?,
            }
        }
        Op::Count => {
            let path = step
                .count
                .as_deref()
                .ok_or(PipelineError::MissingOp(index))?;
            let target = resolve(path, frame)?;
            let len = match &target {
                Value::Array(a) => a.len(),
                Value::Object(m) => m.len(),
                Value::String(s) => s.chars().count(),
                Value::Null => 0,
                other => {
                    return Err(PipelineError::BadStep {
                        step: index,
                        why: format!("count cannot count {}", kind(other)),
                    });
                }
            };
            json!(len)
        }
        Op::Concat => {
            let parts = step
                .concat
                .as_ref()
                .ok_or(PipelineError::MissingOp(index))?;
            let mut out: Vec<Value> = Vec::new();
            let mut size = 2;
            for part in parts {
                match interp(part, frame)? {
                    Value::Array(items) => {
                        for item in items {
                            push_bounded(&mut out, &mut size, item, frame.size_limit)?;
                        }
                    }
                    Value::Null => {}
                    other => push_bounded(&mut out, &mut size, other, frame.size_limit)?,
                }
                if out.len() > ctx.budget.max_map_items {
                    return Err(PipelineError::Budget {
                        what: "map items",
                        limit: ctx.budget.max_map_items,
                    });
                }
            }
            Value::Array(out)
        }
        Op::Template => {
            let template = step
                .template
                .as_deref()
                .ok_or(PipelineError::MissingOp(index))?;
            Value::String(render(template, frame)?)
        }
    };

    Ok(apply_modifiers(value, step))
}

fn apply_modifiers(value: Value, step: &Step) -> Value {
    let mut value = value;
    if let Some(n) = step.take
        && let Value::Array(items) = value
    {
        value = Value::Array(items.into_iter().take(n).collect());
    }
    if step.first.unwrap_or(false)
        && let Value::Array(items) = value
    {
        value = items.into_iter().next().unwrap_or(Value::Null);
    }
    value
}

fn push_bounded(
    out: &mut Vec<Value>,
    size: &mut usize,
    value: Value,
    limit: usize,
) -> Result<(), PipelineError> {
    add(
        size,
        checked(&value, limit)? + usize::from(!out.is_empty()),
        limit,
    )?;
    out.push(value);
    Ok(())
}

/// Project `fields` out of one element. A missing field becomes `null`: a
/// projection is a shape, and a shape with holes is more useful to a model than a
/// hard failure on one row. But when NONE of the requested fields exists, the
/// projection is not a shape with holes, it is a wrong guess about the element: it
/// fails with the element's shape (key names only), so the next attempt is right.
fn project(element: &Value, fields: &[FieldSpec], frame: &Frame) -> Result<Value, PipelineError> {
    if fields.is_empty() {
        return Ok(element.clone());
    }
    let mut out = serde_json::Map::with_capacity(fields.len());
    let mut size = 2;
    let mut any_found = false;
    for field in fields {
        let (path, alias) = match field {
            FieldSpec::Path(p) => (p.clone(), None),
            FieldSpec::Named { from, alias } => (from.clone(), alias.clone()),
        };
        let scoped = Frame {
            vars: frame.vars.clone(),
            item: Some(element.clone()),
            last: element.clone(),
            size_limit: frame.size_limit,
        };
        let full = if path.starts_with('$') {
            path.clone()
        } else {
            format!("$.{path}")
        };
        let found = try_resolve(&full, &scoped)?;
        any_found |= found.is_some();
        let value = found.unwrap_or(Value::Null);
        let key = alias.unwrap_or_else(|| path.rsplit('.').next().unwrap_or(&path).to_string());
        // Duplicate aliases replace rather than accumulate. Remove only after
        // accounting for the old entry, before inserting the new materialization.
        if let Some(old) = out.remove(&key) {
            size = 2 + checked(&out, frame.size_limit)?.saturating_sub(2);
            drop(old);
        }
        add(
            &mut size,
            checked(&key, frame.size_limit)?
                + checked(&value, frame.size_limit)?
                + 1
                + usize::from(!out.is_empty()),
            frame.size_limit,
        )?;
        out.insert(key, value);
    }
    if !any_found && matches!(element, Value::Object(_) | Value::Array(_)) {
        let asked: Vec<String> = fields
            .iter()
            .map(|field| match field {
                FieldSpec::Path(p) => p.clone(),
                FieldSpec::Named { from, .. } => from.clone(),
            })
            .collect();
        return Err(PipelineError::BadPath {
            path: asked.join(", "),
            why: format!(
                "none of these fields exists in the element; found {}",
                super::path::shape(element)
            ),
        });
    }
    Ok(Value::Object(out))
}

/// Render `{{$.a.b}}` placeholders. An inner text that is not a path is left as is.
fn render(template: &str, frame: &Frame) -> Result<String, PipelineError> {
    fn append(out: &mut String, text: &str, limit: usize) -> Result<(), PipelineError> {
        let mut size = out.len();
        add(&mut size, text.len(), limit)?;
        out.push_str(text);
        Ok(())
    }
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        append(&mut out, &rest[..start], frame.size_limit)?;
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            append(&mut out, &rest[start..], frame.size_limit)?;
            checked(&out, frame.size_limit)?;
            return Ok(out);
        };
        let inner = after[..end].trim();
        if inner.starts_with('$') {
            let value = resolve(inner, frame)?;
            match value {
                Value::String(s) => append(&mut out, &s, frame.size_limit)?,
                other => {
                    checked(&other, frame.size_limit)?;
                    append(&mut out, &other.to_string(), frame.size_limit)?;
                }
            }
        } else {
            append(&mut out, &after[..end], frame.size_limit)?;
        }
        rest = &after[end + 2..];
    }
    append(&mut out, rest, frame.size_limit)?;
    checked(&out, frame.size_limit)?;
    Ok(out)
}
