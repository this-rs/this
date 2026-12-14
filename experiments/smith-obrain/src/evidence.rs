use crate::Result;
use obrain::{ObrainDB, Value};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use this_harness::exact_smith::{Operation, SmithWitness};

const SCHEMA: &str = "obrain-exact-evidence/v1";

fn canonical(n: &str) -> Result<i128> {
    let v: i128 = n.parse()?;
    if v.to_string() != n {
        return Err("non-canonical decimal".into());
    }
    Ok(v)
}

// The producer's public verifier checks shape, elementary-operation bounds,
// canonical decimal input, and ID. This implementation independently replays
// the transformation with a different traversal before granting a graph commit.
fn replay(witness: &SmithWitness) -> Result<Json> {
    witness.verify()?;
    let mut m: Vec<Vec<i128>> = witness
        .matrix
        .iter()
        .map(|r| r.iter().copied().map(i128::from).collect())
        .collect();
    let axpy = |target: i128, source: i128, factor: i128| {
        source
            .checked_mul(factor)
            .and_then(|v| target.checked_add(v))
            .ok_or("integer overflow during host replay")
    };
    for op in &witness.report.operations {
        match op {
            Operation::SwapRows { a, b } => m.swap(*a, *b),
            Operation::SwapCols { a, b } => m.iter_mut().for_each(|r| r.swap(*a, *b)),
            Operation::AddRow { dst, src, factor } => {
                let f = canonical(factor)?;
                let updated = m[*dst]
                    .iter()
                    .zip(&m[*src])
                    .map(|(&x, &y)| axpy(x, y, f))
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                m[*dst] = updated;
            }
            Operation::AddCol { dst, src, factor } => {
                let f = canonical(factor)?;
                for r in &mut m {
                    r[*dst] = axpy(r[*dst], r[*src], f)?;
                }
            }
            Operation::NegateRow { row } => {
                for v in &mut m[*row] {
                    *v = v
                        .checked_neg()
                        .ok_or("integer overflow during host replay")?;
                }
            }
        }
    }
    let d = witness
        .report
        .diagonal
        .iter()
        .map(|n| canonical(n))
        .collect::<Result<Vec<_>>>()?;
    let smith = d.iter().all(|n| *n >= 0)
        && d.windows(2).all(|p| {
            if p[0] == 0 {
                p[1] == 0
            } else {
                p[1] % p[0] == 0
            }
        });
    if !smith
        || !m.iter().enumerate().all(|(i, r)| {
            r.iter()
                .enumerate()
                .all(|(j, n)| *n == if i == j { d[i] } else { 0 })
        })
    {
        return Err("the host replay disagrees with the alleged Smith form".into());
    }
    Ok(json!({"diagonal":witness.report.diagonal,"rank":d.iter().filter(|n| **n != 0).count()}))
}

fn digest(kind: &str, payload: &str) -> String {
    let mut h = Sha256::new();
    h.update(SCHEMA);
    h.update([0]);
    h.update(kind);
    h.update([0]);
    h.update(payload);
    h.finalize()
        .iter()
        .fold(String::from("sha256:"), |mut s, b| {
            write!(s, "{b:02x}").expect("String writes cannot fail");
            s
        })
}
struct Artifact {
    kind: &'static str,
    id: String,
    payload: String,
}
fn artifact(kind: &'static str, json: Json) -> Result<Artifact> {
    let payload = serde_json::to_string(&json)?;
    Ok(Artifact {
        kind,
        id: digest(kind, &payload),
        payload,
    })
}
pub struct Publication {
    artifacts: [Artifact; 5],
    verification: Artifact,
}
impl Publication {
    pub fn from_verified(witness: &SmithWitness) -> Result<Self> {
        let outcome = replay(witness)?;
        let artifacts = [
            artifact("input", json!(witness.matrix))?,
            artifact("certificate", json!(witness.report))?,
            artifact(
                "hypotheses",
                json!({"ring":"Z","schema":"smith/v1","max_dimension":8,
                "max_abs_input_coefficient":1_000_000,"max_operations":512}),
            )?,
            artifact(
                "verifier",
                json!({"implementation":"checked-replay/v1",
                "source_digest":digest("verifier-source", include_str!("evidence.rs"))}),
            )?,
            artifact("outcome", outcome)?,
        ];
        let refs: BTreeMap<_, _> = artifacts.iter().map(|a| (a.kind, &a.id)).collect();
        let verification = artifact(
            "verification",
            json!({
                "artifacts":refs,"status":"verified_exact","producer_witness_id":witness.witness_id
            }),
        )?;
        Ok(Self {
            artifacts,
            verification,
        })
    }

    pub fn id(&self) -> &str {
        &self.verification.id
    }

    pub fn inventory(&self, db: &ObrainDB, insert: bool) -> Result<()> {
        let mut s = db.session();
        if insert {
            s.begin_transaction()?;
        }
        // A conflict vetoes the whole transaction; Session::drop rolls it back.
        for a in self.artifacts.iter().chain([&self.verification]) {
            let v = params(&[
                ("id", &a.id),
                ("kind", a.kind),
                ("schema", SCHEMA),
                ("payload", &a.payload),
            ]);
            let found = s.execute_with_params(
                "MATCH (a:EvidenceArtifact {id:$id}) RETURN a.kind,a.schema,a.payload",
                v.clone(),
            )?;
            let expected = [
                Value::from(a.kind),
                Value::from(SCHEMA),
                Value::from(a.payload.as_str()),
            ];
            match found.rows.as_slice() {
                [] if insert => {
                    s.execute_with_params(
                    "INSERT (:EvidenceArtifact {id:$id,kind:$kind,schema:$schema,payload:$payload})",v)?;
                }
                [row] if row.as_slice() == expected => (),
                _ => {
                    return Err(
                        format!("missing, conflicting or duplicate artifact: {}", a.id).into(),
                    );
                }
            }
        }
        let relations = [
            "REPLAYS_INPUT",
            "REPLAYS_CERTIFICATE",
            "VALID_UNDER",
            "EXECUTED_BY",
            "CONFIRMED_OUTCOME",
        ];
        for (a, kind) in self.artifacts.iter().zip(relations) {
            let v = params(&[("a", self.id()), ("b", &a.id), ("kind", kind)]);
            let n:i64=s.execute_with_params(
                "MATCH (a:EvidenceArtifact {id:$a})-[e:EVIDENCE_REL {kind:$kind}]->(b:EvidenceArtifact {id:$b}) RETURN COUNT(e)",v.clone())?.scalar()?;
            match n {
                0 if insert => {
                    s.execute_with_params(
                    "MATCH (a:EvidenceArtifact {id:$a}),(b:EvidenceArtifact {id:$b}) INSERT (a)-[:EVIDENCE_REL {kind:$kind}]->(b)",v)?;
                }
                1 => (),
                _ => return Err("missing or duplicate evidence relationship".into()),
            }
        }
        if insert {
            s.commit()?;
        }
        Ok(())
    }
}
pub fn params(fields: &[(&str, &str)]) -> HashMap<String, Value> {
    fields
        .iter()
        .map(|(k, v)| (String::from(*k), Value::from(*v)))
        .collect()
}
