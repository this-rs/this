//! Candidate shared interpretation planner (native This, no parser or tool authority).
//! Both legacy `require_graph` and archive `admit` must construct the same bounded
//! authenticated evidence view, retaining original Obrain/record identities. This
//! module is tested as an isolated integration-test module, not yet wired into either
//! generation route. It never interprets external text as facts or authorizations.
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use this_brain::resolve::{Limits, Theory};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScopeStamp {
    pub scope: String,
    pub epoch: u64,
    pub version: u64,
}
/// Construct only from the actual admitted Obrain graph/capsule. `truth: None`
/// is UNKNOWN evidence, never false or a license for a candidate to invent it.
#[derive(Clone, Debug)]
pub struct Evidence {
    pub stamp: ScopeStamp,
    pub atom: String,
    pub truth: Option<bool>,
    pub provenance: String,
}
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
pub struct Reading {
    pub intent: String,
    pub focus: String,
    pub time: String,
    pub requirements: Vec<String>,
}
#[derive(Clone, Debug)]
pub struct AdmittedInterpretations {
    pub stamp: ScopeStamp,
    pub evidence: Vec<Evidence>,
    pub readings: Vec<Reading>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verdict {
    Follows,
    RuledOut,
    Open,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Decision {
    Selected(usize),
    Ambiguous,
    NeedsEvidence,
    NoAdmissibleReading,
    ContradictoryEvidence,
    Unverified,
}
#[derive(Clone, Debug)]
pub struct Receipt {
    pub decision: Decision,
    pub base: Value,
    pub joint: Option<Value>,
    pub eligible: Vec<Verdict>,
    pub choices: Vec<Verdict>,
    pub calls: usize,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Refusal {
    Resource,
    Scope,
    MalformedEvidence,
    MalformedReading,
    Engine(String),
}
const MAX_FACTS: usize = 64;
const MAX_READINGS: usize = 16;
const MAX_REQUIREMENTS: usize = 16;
fn atom_ok(a: &str) -> bool {
    !a.is_empty()
        && a.len() <= 80
        && !a.starts_with("interpret_internal_")
        && a.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn sign_atom(lit: &str) -> &str {
    lit.strip_prefix('!').unwrap_or(lit)
}
fn proof_status(answer: &Value, lit: &str) -> Verdict {
    let Some(w) = answer["why"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["literal"].as_str() == Some(lit)))
    else {
        return Verdict::Open;
    };
    if w["proved"] != true || w["level"] != "certain" {
        return Verdict::Open;
    }
    match w["verdict"].as_str() {
        Some("follows") => Verdict::Follows,
        Some("ruled_out") => Verdict::RuledOut,
        _ => Verdict::Open,
    }
}
fn run(request: &Value, limits: Limits) -> Result<Value, Refusal> {
    let (t, q) = Theory::parse(request).map_err(Refusal::Engine)?;
    Ok(t.resolve(&q, limits).json(&t))
}
fn eligible(i: usize) -> String {
    format!("interpret_internal_eligible_{i}")
}
fn pick(i: usize) -> String {
    format!("interpret_internal_pick_{i}")
}
fn request(view: &AdmittedInterpretations) -> Result<(Vec<String>, Vec<Value>), Refusal> {
    if view.stamp.scope.is_empty() || view.stamp.scope.len() > 128 || view.stamp.version == 0 {
        return Err(Refusal::Scope);
    }
    if view.evidence.len() > MAX_FACTS
        || view.readings.is_empty()
        || view.readings.len() > MAX_READINGS
    {
        return Err(Refusal::Resource);
    }
    let mut atoms = BTreeSet::new();
    let mut proofs = BTreeSet::new();
    let mut known = BTreeSet::new();
    for f in &view.evidence {
        if f.stamp != view.stamp {
            return Err(Refusal::Scope);
        }
        if !atom_ok(&f.atom)
            || f.provenance.is_empty()
            || f.provenance.len() > 256
            || !proofs.insert((f.atom.clone(), f.provenance.clone()))
        {
            return Err(Refusal::MalformedEvidence);
        }
        atoms.insert(f.atom.clone());
        if let Some(b) = f.truth {
            known.insert(if b {
                f.atom.clone()
            } else {
                format!("!{}", f.atom)
            });
        }
    }
    let mut unique = BTreeSet::new();
    let mut rules = Vec::new();
    for (i, r) in view.readings.iter().enumerate() {
        if r.intent.is_empty()
            || r.focus.is_empty()
            || r.time.is_empty()
            || [&r.intent, &r.focus, &r.time].iter().any(|x| x.len() > 256)
            || r.requirements.is_empty()
            || r.requirements.len() > MAX_REQUIREMENTS
        {
            return Err(Refusal::MalformedReading);
        }
        let mut req = r.requirements.clone();
        req.sort();
        let count = req.len();
        req.dedup();
        if req.len() != count
            || req
                .iter()
                .any(|l| !atom_ok(sign_atom(l)) || !atoms.contains(sign_atom(l)))
        {
            return Err(Refusal::MalformedReading);
        }
        if !unique.insert((
            r.intent.clone(),
            r.focus.clone(),
            r.time.clone(),
            req.clone(),
        )) {
            return Err(Refusal::MalformedReading);
        }
        let a = eligible(i);
        rules.push(json!({"if":&req,"then":[&a]}));
        rules.push(json!({"if":[a],"then":req}));
    }
    Ok((known.into_iter().collect(), rules))
}
/// Two native multi-why calls at most. Each uses QUICK by default; host caps
/// readings+evidence before constructing rules. Base feasibility is checked
/// independently of the exactly-one choice theory: uniqueness must NEVER infer
/// an unobserved evidence fact into certainty about the intended reading.
pub fn plan(view: &AdmittedInterpretations, limits: Limits) -> Result<Receipt, Refusal> {
    let (known, rules) = request(view)?;
    let n = view.readings.len();
    let asks = (0..n).map(eligible).collect::<Vec<_>>();
    let base = run(
        &json!({"known":&known,"rules":&rules,"why":&asks,"consequences":false}),
        limits,
    )?;
    if base["status"] != "consistent" || base["known_holds"] != true {
        let decision = if base["status"] == "contradiction" && base["conflict"]["proved"] == true {
            Decision::ContradictoryEvidence
        } else {
            Decision::Unverified
        };
        return Ok(Receipt {
            decision,
            base,
            joint: None,
            eligible: vec![],
            choices: vec![],
            calls: 1,
        });
    }
    let verdicts = asks
        .iter()
        .map(|lit| proof_status(&base, lit))
        .collect::<Vec<_>>();
    if verdicts.iter().all(|v| *v == Verdict::RuledOut) {
        return Ok(Receipt {
            decision: Decision::NoAdmissibleReading,
            base,
            joint: None,
            eligible: verdicts,
            choices: vec![],
            calls: 1,
        });
    }
    let picks = (0..n).map(pick).collect::<Vec<_>>();
    let mut constrained = rules;
    constrained.push(json!({"exactly":1,"of":&picks}));
    for i in 0..n {
        constrained.push(json!({"if":[pick(i)],"then":[eligible(i)]}));
    }
    let joint = run(
        &json!({"known":&known,"rules":&constrained,"why":&picks,"consequences":false}),
        limits,
    )?;
    let choice_verdicts = picks
        .iter()
        .map(|lit| proof_status(&joint, lit))
        .collect::<Vec<_>>();
    let follows = verdicts
        .iter()
        .enumerate()
        .filter_map(|(i, v)| (*v == Verdict::Follows).then_some(i))
        .collect::<Vec<_>>();
    let open = verdicts.contains(&Verdict::Open);
    let joint_ok = joint["status"] == "consistent" && joint["known_holds"] == true;
    let decision = if !joint_ok {
        Decision::Unverified
    } else if follows.len() == 1
        && !open
        && choice_verdicts[follows[0]] == Verdict::Follows
        && choice_verdicts
            .iter()
            .enumerate()
            .all(|(i, v)| i == follows[0] || *v == Verdict::RuledOut)
    {
        Decision::Selected(follows[0])
    } else if follows.len() > 1 {
        Decision::Ambiguous
    } else if open {
        Decision::NeedsEvidence
    } else {
        Decision::Unverified
    };
    Ok(Receipt {
        decision,
        base,
        joint: Some(joint),
        eligible: verdicts,
        choices: choice_verdicts,
        calls: 2,
    })
}
/// Baseline deliberately preselects rank-0 then checks it alone. Not a model or
/// actual deployed parser; this is the controlled comparison in the witness.
pub fn preselected_baseline(
    view: &AdmittedInterpretations,
    limits: Limits,
) -> Result<Decision, Refusal> {
    let (known, rules) = request(view)?;
    let a = run(
        &json!({"known":known,"rules":rules,"why":[eligible(0)],"consequences":false}),
        limits,
    )?;
    if a["status"] != "consistent" || a["known_holds"] != true {
        return Ok(
            if a["status"] == "contradiction" && a["conflict"]["proved"] == true {
                Decision::ContradictoryEvidence
            } else {
                Decision::Unverified
            },
        );
    }
    Ok(match proof_status(&a, &eligible(0)) {
        Verdict::Follows => Decision::Selected(0),
        Verdict::RuledOut => Decision::NoAdmissibleReading,
        Verdict::Open => Decision::NeedsEvidence,
    })
}

/// Test-only independent exhaustive Boolean enumeration over unknown evidence.
/// It neither calls the solver nor reads its proof/result.
pub fn oracle(view: &AdmittedInterpretations) -> Result<(Vec<Verdict>, Decision), Refusal> {
    let mut facts = BTreeMap::new();
    for f in &view.evidence {
        let slot = facts.entry(f.atom.clone()).or_insert(None);
        if let Some(next) = f.truth {
            if let Some(old) = *slot {
                if old != next {
                    return Ok((vec![], Decision::ContradictoryEvidence));
                }
            }
            *slot = Some(next);
        }
    }
    let unknown = facts
        .iter()
        .filter_map(|(k, v)| v.is_none().then_some(k.clone()))
        .collect::<Vec<_>>();
    if unknown.len() > 12 {
        return Err(Refusal::Resource);
    }
    let worlds = 1usize << unknown.len();
    let mut count = vec![0usize; view.readings.len()];
    for mask in 0..worlds {
        let mut assignment = facts.clone();
        for (i, k) in unknown.iter().enumerate() {
            assignment.insert(k.clone(), Some(mask & (1 << i) != 0));
        }
        for (i, r) in view.readings.iter().enumerate() {
            if r.requirements
                .iter()
                .all(|l| assignment[sign_atom(l)] == Some(!l.starts_with('!')))
            {
                count[i] += 1;
            }
        }
    }
    let v = count
        .iter()
        .map(|&x| {
            if x == worlds {
                Verdict::Follows
            } else if x == 0 {
                Verdict::RuledOut
            } else {
                Verdict::Open
            }
        })
        .collect::<Vec<_>>();
    let f = v
        .iter()
        .enumerate()
        .filter_map(|(i, x)| (*x == Verdict::Follows).then_some(i))
        .collect::<Vec<_>>();
    let open = v.contains(&Verdict::Open);
    let d = if f.len() == 1 && !open {
        Decision::Selected(f[0])
    } else if f.len() > 1 {
        Decision::Ambiguous
    } else if open {
        Decision::NeedsEvidence
    } else {
        Decision::NoAdmissibleReading
    };
    Ok((v, d))
}
