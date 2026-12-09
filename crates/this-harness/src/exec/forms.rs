//! The request shapes `execute` accepts, and the exact call to send instead of a
//! malformed one. Pure: no toolbox, no permission, no I/O.
//!
//! Parsing only chooses WHAT to run. Every form ends up in the same pipeline and
//! the same dispatcher, so no spelling obtains anything another does not.

use serde_json::{Map, Value, json};

use super::{Pipeline, Step};

/// Longest suggested call quoted back in an error before its payload is elided.
const MAX_QUOTED_BYTES: usize = 600;
const DEFAULT_SEARCH_LIMIT: usize = 10;

const STEPS_EXAMPLE: &str = r#"{"op":"call","steps":[{"call":"tool_name","args":{},"save":"r"},{"select":"$r","fields":["id"]}]}"#;

#[derive(Debug)]
pub(super) enum Request {
    Search {
        query: String,
        limit: usize,
    },
    Describe {
        name: String,
    },
    /// `{op:call,name,args}`: one call whose arguments are passed verbatim.
    Single {
        name: String,
        args: Value,
    },
    Pipeline(Pipeline),
}

impl Request {
    /// The request as interpreted, spelling removed: `{op:call,name,args}`,
    /// `{name,args}`, `{call,arguments}` and the same call as one step all give the
    /// same value. What the repetition guard fingerprints.
    pub(super) fn canonical(&self) -> Value {
        match self {
            Request::Search { query, limit } => json!({"search":query,"limit":limit}),
            Request::Describe { name } => json!({"describe":name}),
            Request::Single { name, args } => json!({"call":name,"args":args}),
            Request::Pipeline(pipeline) => match pipeline.steps.as_slice() {
                [step] if is_plain_call(step) && pipeline.on_error.is_none() => {
                    let lit = step.args.as_ref().and_then(|a| a.get("lit"));
                    json!({"call":step.call,"args":lit.cloned().unwrap_or_else(|| step.args.clone().unwrap_or_else(|| json!({})))})
                }
                _ => serde_json::to_value(pipeline).unwrap_or(Value::Null),
            },
        }
    }
}

fn is_plain_call(step: &Step) -> bool {
    step.call.is_some()
        && step.save.is_none()
        && step.when.is_none()
        && step.on_error.is_none()
        && step.take.is_none()
        && step.first.is_none()
        && step.map.is_none()
        && step.filter.is_none()
        && step.select.is_none()
        && step.fields.is_none()
        && step.count.is_none()
        && step.concat.is_none()
        && step.template.is_none()
}

/// The single-call pipeline: arguments are literal (a `$` string is not a path),
/// exactly as in a direct call.
pub(super) fn single(name: String, args: Value) -> Pipeline {
    Pipeline {
        steps: vec![Step {
            call: Some(name),
            args: Some(json!({ "lit": args })),
            ..Step::default()
        }],
        on_error: None,
    }
}

/// `Err` carries the message for the model: what is wrong and the call to send.
pub(super) fn parse(arguments: &Value) -> Result<Request, String> {
    let Some(object) = arguments.as_object() else {
        // A JSON object sent as a string is the usual mistake here.
        let decoded = arguments
            .as_str()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .filter(Value::is_object);
        return Err(wrong(
            "arguments must be a JSON object, not a string or an array",
            &suggest(decoded.as_ref().unwrap_or(arguments)),
        ));
    };
    let op = match object.get("op") {
        None | Some(Value::Null) => None,
        Some(Value::String(op)) => Some(op.as_str()),
        Some(_) => return Err(wrong("`op` must be a string", &suggest(arguments))),
    };
    match op {
        Some("search") => {
            only(object, &["op", "query", "limit"], "search", arguments)?;
            let query = match object.get("query") {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(q)) => q.clone(),
                Some(_) => return Err(wrong("`query` must be a string", &suggest(arguments))),
            };
            let limit = match object.get("limit") {
                None | Some(Value::Null) => DEFAULT_SEARCH_LIMIT,
                Some(v) => match v.as_u64() {
                    Some(n) => usize::try_from(n).unwrap_or(usize::MAX),
                    None => {
                        return Err(wrong(
                            "`limit` must be a positive integer",
                            &suggest(arguments),
                        ));
                    }
                },
            };
            Ok(Request::Search { query, limit })
        }
        Some("describe") => {
            only(object, &["op", "name", "query"], "describe", arguments)?;
            match (text(object, "name"), text(object, "query")) {
                (Some(name), None) | (None, Some(name)) => Ok(Request::Describe { name }),
                _ => Err(wrong(
                    "op `describe` needs exactly one `name`",
                    &json!({"op":"describe","name":"tool_name"}).to_string(),
                )),
            }
        }
        Some("call") => call(object, arguments),
        None => {
            if object.is_empty() {
                Err(wrong("empty request", &suggest(arguments)))
            } else {
                call(object, arguments)
            }
        }
        Some(other) => Err(wrong(
            &format!(
                "unknown op `{}`: op is search, describe or call",
                quotable(other.to_owned())
            ),
            &suggest(arguments),
        )),
    }
}

fn call(object: &Map<String, Value>, arguments: &Value) -> Result<Request, String> {
    let names: Vec<&str> = ["name", "call", "tool"]
        .into_iter()
        .filter(|k| object.contains_key(*k))
        .collect();
    if object.contains_key("steps") {
        only(object, &["op", "steps", "on_error"], "call", arguments)?;
        let mut body = object.clone();
        body.remove("op");
        return serde_json::from_value::<Pipeline>(Value::Object(body))
            .map(Request::Pipeline)
            .map_err(|error| wrong(&scrub(&error.to_string()), &suggest(arguments)));
    }
    if names.len() != 1 {
        return Err(wrong(
            "a call needs either `name` (one tool) or `steps` (a chain)",
            &suggest(arguments),
        ));
    }
    only(
        object,
        &["op", "name", "call", "tool", "args", "arguments"],
        "call",
        arguments,
    )?;
    let Some(name) = text(object, names[0]) else {
        return Err(wrong(
            "the tool name must be a non-empty string",
            &suggest(arguments),
        ));
    };
    if object.contains_key("args") && object.contains_key("arguments") {
        return Err(wrong("send `args` only once", &suggest(arguments)));
    }
    let args = match object.get("args").or_else(|| object.get("arguments")) {
        None | Some(Value::Null) => json!({}),
        Some(args @ Value::Object(_)) => args.clone(),
        Some(_) => {
            return Err(wrong(
                "`args` must be a JSON object, not a string or an array",
                &suggest(arguments),
            ));
        }
    };
    Ok(Request::Single { name, args })
}

fn only(
    object: &Map<String, Value>,
    allowed: &[&str],
    op: &str,
    arguments: &Value,
) -> Result<(), String> {
    match object.keys().find(|k| !allowed.contains(&k.as_str())) {
        None => Ok(()),
        Some(key) => Err(wrong(
            &format!(
                "unknown field `{}` for op `{op}` (allowed: {})",
                quotable(key.clone()),
                allowed.join(", ")
            ),
            &suggest(arguments),
        )),
    }
}

fn text(object: &Map<String, Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn wrong(why: &str, send: &str) -> String {
    format!("{why}. Send exactly: execute {send}")
}

/// Placeholder for argument values: they are never quoted back. The text of an
/// error is journaled and reaches durable stores, and an argument may hold a
/// password, a token or personal data. The model still has its own arguments.
const SAME_ARGS: &str = "<the same args>";

/// A tool name worth quoting: bounded, so that junk sent as a name is not echoed.
fn quotable(name: String) -> String {
    if name.chars().count() > 80 {
        name.chars().take(80).collect::<String>() + "..."
    } else {
        name
    }
}

/// The well-formed call closest to what was sent. It never invents arguments
/// and never quotes their values: what cannot be recovered becomes an explicit
/// placeholder. A request that was not a call (`describe`, `search`, an unknown
/// `op`) never becomes a call: a model that only wanted to read is not told to
/// act.
pub(super) fn suggest(arguments: &Value) -> String {
    let Some(object) = arguments.as_object() else {
        return json!({"op":"search","query":"what you want to do"}).to_string();
    };
    let name = ["name", "call", "tool"]
        .into_iter()
        .find_map(|k| text(object, k))
        .map(quotable);
    // `steps` or `args` mean the model wanted to run something, whatever it
    // called the op (`search` + `steps` is the observed dead end). Without them,
    // `describe`, `search`, `help`... only wanted to read.
    let wants_call = ["steps", "args", "arguments"]
        .iter()
        .any(|k| object.contains_key(*k));
    match object.get("op").and_then(Value::as_str) {
        None | Some("call") => {}
        Some(_) if wants_call => {}
        Some("search") => {
            let query = text(object, "query")
                .or_else(|| name.clone())
                .unwrap_or_else(|| "what you want to do".into());
            return json!({"op":"search","query":quotable(query)}).to_string();
        }
        Some(_) => {
            let name = name
                .or_else(|| text(object, "query").map(quotable))
                .unwrap_or_else(|| "tool_name".into());
            return json!({"op":"describe","name":name}).to_string();
        }
    }
    if let Some(Value::Array(steps)) = object.get("steps") {
        let steps: Vec<Value> = steps.iter().map(repair_step).collect();
        let mut body = json!({ "steps": steps });
        if let Some(policy @ ("stop" | "skip")) = object.get("on_error").and_then(Value::as_str) {
            body["on_error"] = json!(policy);
        }
        if serde_json::from_value::<Pipeline>(body.clone()).is_ok() {
            body["op"] = json!("call");
            let quoted = body.to_string();
            if quoted.len() <= MAX_QUOTED_BYTES {
                return quoted;
            }
            return r#"{"op":"call","steps":<the same steps>}"#.into();
        }
        return STEPS_EXAMPLE.into();
    }
    if let Some(name) = name {
        let has_args = ["args", "arguments"]
            .iter()
            .any(|k| object.get(*k).is_some_and(|v| !is_empty(v)));
        let args = if has_args {
            json!(SAME_ARGS)
        } else {
            json!({})
        };
        return json!({"op":"call","name":name,"args":args}).to_string();
    }
    if object.get("op").and_then(Value::as_str) == Some("call") {
        return json!({"op":"call","name":"tool_name","args":{}}).to_string();
    }
    json!({"op":"search","query":"what you want to do"}).to_string()
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Object(map) => map.is_empty(),
        Value::String(s) => s.is_empty(),
        _ => false,
    }
}

/// A step with its keys spelled right and every argument value elided.
fn repair_step(step: &Value) -> Value {
    let Some(object) = step.as_object() else {
        return json!("<a step object>");
    };
    let mut out = object.clone();
    for (from, to) in [("tool", "call"), ("name", "call"), ("arguments", "args")] {
        if !out.contains_key(to)
            && let Some(value) = out.remove(from)
        {
            out.insert(to.into(), value);
        }
    }
    if out.get("args").is_some_and(|v| !is_empty(v)) {
        out.insert("args".into(), json!(SAME_ARGS));
    }
    // Other values (templates, literals in `when`) can hold data as well.
    for key in ["when", "template", "concat"] {
        if out.contains_key(key) {
            out.insert(key.into(), json!("<the same>"));
        }
    }
    Value::Object(out)
}

/// A serde error with the offending value removed: serde quotes it
/// (`invalid type: string "..."`).
pub(super) fn scrub(error: &str) -> String {
    let mut out = String::new();
    let mut rest = error;
    while let Some(at) = rest.find("string \"") {
        let start = at + "string \"".len();
        out.push_str(&rest[..start]);
        match rest[start..]
            .find("\", expected")
            .or_else(|| rest[start..].find("\", "))
        {
            Some(end) => {
                out.push_str("...");
                rest = &rest[start + end..];
            }
            None => {
                out.push_str("...\"");
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}
