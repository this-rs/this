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

fn step_into(mut value: &Value, segs: &[Seg], path: &str) -> Result<Value, PipelineError> {
    for seg in segs {
        match seg {
            Seg::Key(k) => {
                value = value.get(k).ok_or_else(|| PipelineError::BadPath {
                    path: path.to_string(),
                    why: format!("no key {k:?} here"),
                })?;
            }
            Seg::Index(i) => {
                value = value.get(*i).ok_or_else(|| PipelineError::BadPath {
                    path: path.to_string(),
                    why: format!("no index [{i}] here"),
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
