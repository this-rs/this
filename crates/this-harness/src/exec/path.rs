//! Path resolution and literal interpolation. No I/O.

use super::PipelineError;
use super::size::{add, checked};
use serde_json::Value;
use std::collections::HashMap;

// ── paths ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
enum Seg {
    Key(String),
    Index(usize),
}

/// Split `$name.a.b[0]` into the root variable (if any) and the segments.
fn parse_path(path: &str) -> Result<(Option<String>, Vec<Seg>), PipelineError> {
    let bad = |why: &str| PipelineError::BadPath {
        path: path.to_string(),
        why: why.to_string(),
    };
    let rest = path
        .strip_prefix('$')
        .ok_or_else(|| bad("must start with '$'"))?;
    let (root, rest) = if rest.is_empty() || rest.starts_with('.') || rest.starts_with('[') {
        (None, rest)
    } else {
        let end = rest.find(['.', '[']).unwrap_or(rest.len());
        (Some(rest[..end].to_string()), &rest[end..])
    };
    let mut segs = Vec::new();
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'.' => {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end] != b'.' && bytes[end] != b'[' {
                    end += 1;
                }
                if end == start {
                    return Err(bad("empty key"));
                }
                segs.push(Seg::Key(rest[start..end].to_string()));
                i = end;
            }
            b'[' => {
                let close = rest[i..]
                    .find(']')
                    .map(|p| i + p)
                    .ok_or_else(|| bad("unclosed '['"))?;
                let raw = &rest[i + 1..close];
                let index: usize = raw
                    .parse()
                    .map_err(|_| bad(&format!("index {raw:?} is not a number")))?;
                segs.push(Seg::Index(index));
                i = close + 1;
            }
            _ => return Err(bad("unexpected character outside a key")),
        }
    }
    Ok((root, segs))
}

/// The evaluation frame: saved variables, the current item, the last value.
#[derive(Debug, Clone)]
pub(super) struct Frame {
    pub(super) vars: HashMap<String, Value>,
    pub(super) item: Option<Value>,
    pub(super) last: Value,
    pub(super) size_limit: usize,
}

impl Frame {
    pub(super) fn current(&self) -> &Value {
        self.item.as_ref().unwrap_or(&self.last)
    }
}

/// What a value IS, without what it CONTAINS: key names, lengths and types only — never a
/// value. A model that missed a path guesses the next one blind; telling it the shape it hit
/// turns a chain of retries into one correction (measured on the Atelier, 08/12/2026: 15 of 66
/// `execute` calls failed, retried one projection at a time, ~3–4 s per retry).
pub(super) fn shape(value: &Value) -> String {
    const MAX_KEYS: usize = 24;
    match value {
        Value::Object(map) => {
            if map.is_empty() {
                return "an empty object".into();
            }
            let mut keys: Vec<&str> = map.keys().map(String::as_str).take(MAX_KEYS).collect();
            keys.sort_unstable();
            let more = map.len().saturating_sub(MAX_KEYS);
            let more = if more > 0 {
                format!(" (+{more} more)")
            } else {
                String::new()
            };
            format!("an object with keys: {}{more}", keys.join(", "))
        }
        Value::Array(items) => match items.first() {
            None => "an empty array".into(),
            Some(first) => format!(
                "an array of {} item(s) — index it ([0]) or iterate it; item [0] is {}",
                items.len(),
                match first {
                    Value::Object(_) | Value::Array(_) => shape_flat(first),
                    other => kind(other).into(),
                }
            ),
        },
        other => kind(other).into(),
    }
}

/// One level only, for the first item of an array.
fn shape_flat(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&str> = map.keys().map(String::as_str).take(24).collect();
            keys.sort_unstable();
            format!("an object with keys: {}", keys.join(", "))
        }
        Value::Array(items) => format!("an array of {} item(s)", items.len()),
        other => kind(other).into(),
    }
}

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

fn step_into(mut value: &Value, segs: &[Seg], path: &str) -> Result<Value, PipelineError> {
    for seg in segs {
        match seg {
            Seg::Key(k) => {
                value = value.get(k).ok_or_else(|| PipelineError::BadPath {
                    path: path.to_string(),
                    why: format!("no key {k:?} here; found {}", shape(value)),
                })?;
            }
            Seg::Index(i) => {
                value = value.get(*i).ok_or_else(|| PipelineError::BadPath {
                    path: path.to_string(),
                    why: format!("no index [{i}] here; found {}", shape(value)),
                })?;
            }
        }
    }
    Ok(value.clone())
}

/// Resolve a `$`-path against the frame.
pub(super) fn resolve(path: &str, frame: &Frame) -> Result<Value, PipelineError> {
    let (root, segs) = parse_path(path)?;
    match root {
        None => step_into(frame.current(), &segs, path),
        Some(name) => {
            let base = frame
                .vars
                .get(&name)
                .ok_or(PipelineError::UnknownVariable { name })?;
            step_into(base, &segs, path)
        }
    }
}

/// Resolve a path, or `None` when it does not exist (used by `exists`, `empty`).
pub(super) fn try_resolve(path: &str, frame: &Frame) -> Result<Option<Value>, PipelineError> {
    match resolve(path, frame) {
        Ok(v) => Ok(Some(v)),
        Err(PipelineError::BadPath { .. } | PipelineError::UnknownVariable { .. }) => Ok(None),
        Err(other) => Err(other),
    }
}

/// Substitute every `$`-path in an argument tree; `{"lit": …}` is literal.
pub(super) fn interp(value: &Value, frame: &Frame) -> Result<Value, PipelineError> {
    let limit = frame.size_limit;
    match value {
        Value::String(s) if s.starts_with('$') => resolve(s, frame),
        Value::Object(map) if map.len() == 1 && map.contains_key("lit") => {
            checked(&map["lit"], limit)?;
            Ok(map["lit"].clone())
        }
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            let mut size = 2;
            for (k, v) in map {
                let v = interp(v, frame)?;
                add(
                    &mut size,
                    checked(k, limit)? + checked(&v, limit)? + 1 + usize::from(!out.is_empty()),
                    limit,
                )?;
                out.insert(k.clone(), v);
            }
            Ok(Value::Object(out))
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            let mut size = 2;
            for item in items {
                let value = interp(item, frame)?;
                add(
                    &mut size,
                    checked(&value, limit)? + usize::from(!out.is_empty()),
                    limit,
                )?;
                out.push(value);
            }
            Ok(Value::Array(out))
        }
        other => {
            checked(other, limit)?;
            Ok(other.clone())
        }
    }
}
