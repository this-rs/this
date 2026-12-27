//! An opt-in, bounded exact calculator. Mathematical evidence is a replayable
//! certificate; text from the model is never a certificate and is never written here.

use crate::{Cancel, Outcome, ToolCall, ToolSpec, Toolbox};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::rc::Rc;
use this_agent::evidence::Declaration;

pub const TOOL: &str = "exact_smith";
pub const SCHEMA: &str = "smith/v1";
pub const MAX_DIMENSION: usize = 8;
pub const MAX_INPUT: i64 = 1_000_000;
pub const MAX_OPERATIONS: usize = 512;
const MAX_INTERMEDIATE: i128 = 1_000_000_000_000_000_000_000_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmithError {
    Input,
    Bound,
    Certificate,
}

impl std::fmt::Display for SmithError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Input => {
                "expected a rectangular 1–8 by 1–8 integer matrix, entries in ±1,000,000"
            }
            Self::Bound => {
                "exact calculation stopped at its operation or integer bound; no certificate"
            }
            Self::Certificate => "invalid Smith certificate",
        })
    }
}
impl std::error::Error for SmithError {}

/// Each operation is invertible over the integers. Indices start at zero;
/// factors are canonical decimal strings (no rounding in JS/JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    SwapRows {
        a: usize,
        b: usize,
    },
    SwapCols {
        a: usize,
        b: usize,
    },
    AddRow {
        dst: usize,
        src: usize,
        factor: String,
    },
    AddCol {
        dst: usize,
        src: usize,
        factor: String,
    },
    NegateRow {
        row: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmithReport {
    pub schema: String,
    pub rows: usize,
    pub cols: usize,
    /// Positive divisibility chain followed by zeroes, length min(rows, cols).
    pub diagonal: Vec<String>,
    pub operations: Vec<Operation>,
}

type Matrix = Vec<Vec<i128>>;

fn matrix(input: &[Vec<i64>]) -> Result<Matrix, SmithError> {
    let n = input.first().map_or(0, Vec::len);
    if input.is_empty()
        || input.len() > MAX_DIMENSION
        || n == 0
        || n > MAX_DIMENSION
        || input
            .iter()
            .any(|r| r.len() != n || r.iter().any(|x| !(-MAX_INPUT..=MAX_INPUT).contains(x)))
    {
        return Err(SmithError::Input);
    }
    Ok(input
        .iter()
        .map(|r| r.iter().copied().map(i128::from).collect())
        .collect())
}

fn decimal(s: &str) -> Result<i128, SmithError> {
    if s.len() > 32 {
        return Err(SmithError::Bound);
    }
    let x = s.parse::<i128>().map_err(|_| SmithError::Certificate)?;
    if x.to_string() != s {
        return Err(SmithError::Certificate);
    }
    bounded(x)
}

fn bounded(x: i128) -> Result<i128, SmithError> {
    if (-MAX_INTERMEDIATE..=MAX_INTERMEDIATE).contains(&x) {
        Ok(x)
    } else {
        Err(SmithError::Bound)
    }
}

fn add_multiple(x: i128, y: i128, c: i128) -> Result<i128, SmithError> {
    bounded(
        y.checked_mul(c)
            .and_then(|v| x.checked_add(v))
            .ok_or(SmithError::Bound)?,
    )
}

fn apply(a: &mut Matrix, op: &Operation) -> Result<(), SmithError> {
    let (m, n) = (a.len(), a[0].len());
    match op {
        Operation::SwapRows { a: i, b: j } if *i < m && *j < m && i != j => a.swap(*i, *j),
        Operation::SwapCols { a: i, b: j } if *i < n && *j < n && i != j => {
            for row in a {
                row.swap(*i, *j);
            }
        }
        Operation::AddRow { dst, src, factor } if *dst < m && *src < m && dst != src => {
            let c = decimal(factor)?;
            let src = a[*src].clone();
            for (x, y) in a[*dst].iter_mut().zip(src) {
                *x = add_multiple(*x, y, c)?;
            }
        }
        Operation::AddCol { dst, src, factor } if *dst < n && *src < n && dst != src => {
            let c = decimal(factor)?;
            for row in a {
                row[*dst] = add_multiple(row[*dst], row[*src], c)?;
            }
        }
        Operation::NegateRow { row } if *row < m => {
            for x in &mut a[*row] {
                *x = -*x;
            }
        }
        _ => return Err(SmithError::Certificate),
    }
    Ok(())
}

impl SmithReport {
    /// Replay from the original matrix even when the certificate came from a
    /// model, a file, or the graph. The matching diagonal is not sufficient:
    /// validate shape, invertibility of each operation, sign and divisibility.
    pub fn verify(&self, input: &[Vec<i64>]) -> Result<(), SmithError> {
        let mut a = matrix(input)?;
        let (m, n) = (a.len(), a[0].len());
        if self.schema != SCHEMA
            || self.rows != m
            || self.cols != n
            || self.diagonal.len() != m.min(n)
            || self.operations.len() > MAX_OPERATIONS
        {
            return Err(SmithError::Certificate);
        }
        let d = self
            .diagonal
            .iter()
            .map(|x| decimal(x))
            .collect::<Result<Vec<_>, _>>()?;
        if d.iter().any(|x| *x < 0)
            || d.windows(2).any(|p| {
                if p[0] == 0 {
                    p[1] != 0
                } else {
                    p[1] % p[0] != 0
                }
            })
        {
            return Err(SmithError::Certificate);
        }
        for op in &self.operations {
            apply(&mut a, op)?;
        }
        for (i, row) in a.iter().enumerate() {
            for (j, x) in row.iter().enumerate() {
                if *x != if i == j { d[i] } else { 0 } {
                    return Err(SmithError::Certificate);
                }
            }
        }
        Ok(())
    }

    /// Content ID for a host-side record. Verify *before* admitting an ID.
    /// No conversation authority or proof of a larger theorem is implied.
    pub fn verified_id(&self, input: &[Vec<i64>]) -> Result<String, SmithError> {
        self.verify(input)?;
        let json = serde_json::to_string(&(input, self)).map_err(|_| SmithError::Certificate)?;
        Ok(format!(
            "smith:{}",
            crate::out_hash(&format!("this-harness:smith-witness/v1\0{json}"))
        ))
    }
}

/// Compute a normal form using elementary row/column operations over ℤ.
/// Pivot reductions are Euclidean. A residual block not divisible by the
/// pivot is mixed into the pivot row before advancing. Every work-limited
/// failure returns an error, never a partial diagonal presented as exact.
pub fn smith(input: &[Vec<i64>]) -> Result<SmithReport, SmithError> {
    let mut a = matrix(input)?;
    let (m, n) = (a.len(), a[0].len());
    let mut ops = Vec::new();
    let mut do_op = |a: &mut Matrix, op| -> Result<(), SmithError> {
        if ops.len() == MAX_OPERATIONS {
            return Err(SmithError::Bound);
        }
        apply(a, &op)?;
        ops.push(op);
        Ok(())
    };
    for k in 0..m.min(n) {
        let Some((i, j)) = (k..m)
            .flat_map(|i| (k..n).map(move |j| (i, j)))
            .filter(|&(i, j)| a[i][j] != 0)
            .min_by_key(|&(i, j)| a[i][j].abs())
        else {
            break;
        };
        if i != k {
            do_op(&mut a, Operation::SwapRows { a: k, b: i })?;
        }
        if j != k {
            do_op(&mut a, Operation::SwapCols { a: k, b: j })?;
        }
        'reduce: loop {
            let p = a[k][k];
            for i in k + 1..m {
                if a[i][k] == 0 {
                    continue;
                }
                let q = a[i][k] / p;
                if q != 0 {
                    do_op(
                        &mut a,
                        Operation::AddRow {
                            dst: i,
                            src: k,
                            factor: (-q).to_string(),
                        },
                    )?;
                }
                if a[i][k] != 0 {
                    do_op(&mut a, Operation::SwapRows { a: k, b: i })?;
                    continue 'reduce;
                }
            }
            for j in k + 1..n {
                if a[k][j] == 0 {
                    continue;
                }
                let q = a[k][j] / p;
                if q != 0 {
                    do_op(
                        &mut a,
                        Operation::AddCol {
                            dst: j,
                            src: k,
                            factor: (-q).to_string(),
                        },
                    )?;
                }
                if a[k][j] != 0 {
                    do_op(&mut a, Operation::SwapCols { a: k, b: j })?;
                    continue 'reduce;
                }
            }
            if let Some(i) = (k + 1..m).find(|&i| (k + 1..n).any(|j| a[i][j] % p != 0)) {
                do_op(
                    &mut a,
                    Operation::AddRow {
                        dst: k,
                        src: i,
                        factor: "1".into(),
                    },
                )?;
                continue 'reduce;
            }
            break;
        }
        if a[k][k] < 0 {
            do_op(&mut a, Operation::NegateRow { row: k })?;
        }
    }
    let result = SmithReport {
        schema: SCHEMA.into(),
        rows: m,
        cols: n,
        diagonal: (0..m.min(n)).map(|k| a[k][k].to_string()).collect(),
        operations: ops,
    };
    result.verify(input)?;
    Ok(result)
}

/// The data a host can admit to its own evidence store. The matrix and replay
/// are both required; matching an ID or claimed diagonal alone is not evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmithWitness {
    pub witness_id: String,
    pub matrix: Vec<Vec<i64>>,
    pub report: SmithReport,
}
impl SmithWitness {
    pub fn verify(&self) -> Result<(), SmithError> {
        if self.report.verified_id(&self.matrix)? == self.witness_id {
            Ok(())
        } else {
            Err(SmithError::Certificate)
        }
    }
}

/// Optional recording port. Installing it is a separate choice from installing
/// the calculator; the trusted host owns scope, transaction and deduplication
/// by witness ID, not the model or the contents of the argument matrix.
#[async_trait(?Send)]
pub trait SmithEvidenceSink {
    async fn record_verified(
        &self,
        witness: &SmithWitness,
        cancel: &Cancel,
    ) -> Result<(), SmithStorageError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmithStorageError;

/// Can be installed alone or composed through `Toolboxes`. With no sink it is
/// pure: no environment, filesystem, network, or graph access.
#[derive(Default)]
pub struct SmithTool {
    sink: Option<Rc<dyn SmithEvidenceSink>>,
}

impl SmithTool {
    pub fn with_evidence(sink: Rc<dyn SmithEvidenceSink>) -> Self {
        Self { sink: Some(sink) }
    }

    pub fn spec() -> ToolSpec {
        ToolSpec {
            name: TOOL.into(),
            description: "Exact Smith normal form over the integers. Returns a verified diagonal and a witness ID; may refuse inputs above its bounded arithmetic limits. No external writes.".into(),
            parameters: json!({"type":"object","additionalProperties":false,"required":["matrix"],
                "properties":{"matrix":{"type":"array","minItems":1,"maxItems":MAX_DIMENSION,
                    "items":{"type":"array","minItems":1,"maxItems":MAX_DIMENSION,
                        "items":{"type":"integer","minimum":-MAX_INPUT,"maximum":MAX_INPUT}}}}}),
            parallel_safe: false,
        }
    }

    pub fn execute(arguments: &Value) -> Outcome {
        let read = || {
            let fields = arguments.as_object()?;
            if fields.len() != 1 {
                return None;
            }
            let rows = fields.get("matrix")?.as_array()?;
            if rows.is_empty() || rows.len() > MAX_DIMENSION {
                return None;
            }
            rows.iter()
                .map(|r| {
                    let r = r.as_array()?;
                    if r.is_empty() || r.len() > MAX_DIMENSION {
                        return None;
                    }
                    r.iter().map(Value::as_i64).collect::<Option<Vec<_>>>()
                })
                .collect::<Option<Vec<_>>>()
        };
        let Some(input) = read() else {
            return Outcome::invalid_arguments(SmithError::Input.to_string(), "smith-input");
        };
        let run = || {
            let report = smith(&input)?;
            let id = report.verified_id(&input)?;
            Ok::<_, SmithError>((report, id))
        };
        match run() {
            Ok((report, id)) => {
                let rank = report.diagonal.iter().filter(|v| v.as_str() != "0").count();
                Outcome::ok(format!(
                    "Smith over Z: diagonal [{}], rank {rank}, witness {id}.",
                    report.diagonal.join(", ")
                ))
                .with_structured(json!(SmithWitness {
                    witness_id: id,
                    matrix: input,
                    report
                }))
            }
            Err(SmithError::Input) => {
                Outcome::invalid_arguments(SmithError::Input.to_string(), "smith-input")
            }
            Err(e) => Outcome::refused(e.to_string(), "smith-incomplete"),
        }
    }
}

#[async_trait(?Send)]
impl Toolbox for SmithTool {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut spec = Self::spec();
        if self.sink.is_some() {
            spec.description.push_str(" Records the verified witness in the host-configured evidence store when available.");
        }
        vec![spec]
    }

    fn declarations(&self) -> Vec<Declaration> {
        vec![if self.sink.is_some() {
            Declaration::notes(TOOL)
        } else {
            Declaration::reads(TOOL)
        }]
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        self.call_with_cancel(call, &Cancel::new()).await
    }

    async fn call_with_cancel(&self, call: &ToolCall, cancel: &Cancel) -> Outcome {
        if call.name != TOOL {
            return Outcome::refused("Unknown exact calculation.", "smith-unknown-tool");
        }
        if cancel.is_cancelled() {
            return Outcome::refused("Cancelled before the exact calculation.", "smith-cancelled");
        }
        let mut outcome = Self::execute(&call.arguments);
        if let (Some(sink), Some(data)) = (&self.sink, &outcome.structured) {
            // Serialized data sent to application projections is not itself an
            // attestation. Replay the bounded typed certificate before handoff.
            let accepted = serde_json::from_value::<SmithWitness>(data.clone())
                .ok()
                .filter(|w| w.verify().is_ok());
            if let Some(witness) = accepted
                && !cancel.is_cancelled()
                && sink.record_verified(&witness, cancel).await.is_ok()
            {
                outcome.text.push_str(" Witness recorded by the host.");
            } else {
                outcome.text.push_str(" Witness storage not confirmed.");
            }
        }
        outcome
    }
}
