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
            &format!("unknown op `{other}`: op is search, describe or call"),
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
            .map_err(|error| wrong(&error.to_string(), &suggest(arguments)));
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
                "unknown field `{key}` for op `{op}` (allowed: {})",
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

/// The well-formed call closest to what was sent. It never invents arguments:
/// what cannot be recovered becomes an explicit placeholder.
fn suggest(arguments: &Value) -> String {
    let Some(object) = arguments.as_object() else {
        return json!({"op":"search","query":"what you want to do"}).to_string();
    };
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
    let name = ["name", "call", "tool"]
        .into_iter()
        .find_map(|k| text(object, k));
    if let Some(name) = name {
        let args = object
            .get("args")
            .or_else(|| object.get("arguments"))
            .map(|v| match v {
                Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| v.clone()),
                other => other.clone(),
            })
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        let quoted = json!({"op":"call","name":name,"args":args}).to_string();
        if quoted.len() <= MAX_QUOTED_BYTES {
            return quoted;
        }
        return format!(
            r#"{{"op":"call","name":{},"args":<the same args>}}"#,
            Value::String(name)
        );
    }
    if object.get("op").and_then(Value::as_str) == Some("call") {
        return json!({"op":"call","name":"tool_name","args":{}}).to_string();
    }
    json!({"op":"search","query":object.get("query").and_then(Value::as_str).unwrap_or("what you want to do")})
        .to_string()
}

fn repair_step(step: &Value) -> Value {
    let Some(object) = step.as_object() else {
        return step.clone();
    };
    let mut out = object.clone();
    for (from, to) in [("tool", "call"), ("name", "call"), ("arguments", "args")] {
        if !out.contains_key(to)
            && let Some(value) = out.remove(from)
        {
            out.insert(to.into(), value);
        }
    }
    Value::Object(out)
}
