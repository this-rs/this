//! Optional host boundary for the live native monitor. No monitor, source,
//! grant or user-controlled projection is accepted from a dialogue JSON field.
use crate::descent::instrument::{Axis, Capability, Instrument, Key, Kind, Monitor, Stamp};
use serde_json::{Value, json};

pub const BRAIN: &str = "brain.semantic";
#[cfg(feature = "lab-dialogue")]
pub const IRIS: &str = "iris.budget";
#[cfg(feature = "lab-dialogue")]
pub const REFERENCE: &str = "iris.reference";

pub fn key(id: &str) -> Key {
    Key {
        id: id.to_owned(),
        version: 1,
    }
}

fn code(name: &str, operator: &str, domain: &str) -> Instrument {
    Instrument {
        key: key(name),
        schema: format!("{name}/1"),
        domain: domain.into(),
        excludes: "Open-world truth, intent quality and real expenditure".into(),
        operator: operator.into(),
        input_ports: vec![],
        output: Axis {
            phenomenon: name.into(),
            unit: "code".into(),
            scale: 1,
            resolution: 1,
        },
        parameter: [0, 0],
        kind: Kind::Measured,
        uncertainty: 0,
        cost: 1,
        max_age_ticks: 0,
    }
}

/// Register once per monitor. The codes describe actual engine dispositions.
pub fn register(m: &mut Monitor, access: Capability) -> Result<(), String> {
    m.register(
        code(
            BRAIN,
            "proved polarity, 1 follows / 0 ruled out / 2 unresolved",
            "compose_semantics, one literal",
        ),
        access,
        |v, _, _| {
            let why = &v["output"]["semantic"]["why"][0];
            match (why["proved"].as_bool(), why["verdict"].as_str()) {
                (Some(true), Some("follows")) => Ok(1),
                (Some(true), Some("ruled_out")) => Ok(0),
                _ if v["output"]["kind"] == "unknown" => Ok(2),
                _ => Err("no readable semantic disposition".into()),
            }
        },
    )?;
    #[cfg(feature = "lab-dialogue")]
    m.register(
        code(
            IRIS,
            "goal query, 1 within / 0 beyond / 2 ambiguous",
            "graph-checked native turn / budget query",
        ),
        access,
        |v, _, _| {
            let q = &v["world"]["goal_spec_query"];
            if v["act"] != "goal_spec_query" || q["authority"] != false {
                return Err("no read-only budget query".into());
            }
            match q["result"]["status"].as_str() {
                Some("within_cap") => Ok(1),
                Some("above_cap" | "at_excluded_bound") => Ok(0),
                Some("ambiguous_scope") => Ok(2),
                _ => Err("unresolved budget query".into()),
            }
        },
    )?;
    Ok(())
}

/// Install before capturing a turn. Shares the budget capture, but never
/// interprets an answer to a clarification as a price or a permission.
#[cfg(feature = "lab-dialogue")]
pub fn register_reference(m: &mut Monitor, access: Capability) -> Result<(), String> {
    let mut spec = code(
        REFERENCE,
        "project reference, 1 clarification / 0 selected",
        "read-only follow-up immediately after a graph-checked goal episode",
    );
    spec.schema = format!("{IRIS}/1");
    m.register(spec, access, |capture, _, _| {
        reference(capture).ok_or_else(|| "no supported project-reference evidence".into())
    })
}

#[cfg(feature = "lab-dialogue")]
fn reference(capture: &Value) -> Option<i64> {
    use std::collections::BTreeSet;
    let t = &capture["turn"];
    let [effect] = t["effects"].as_array()?.as_slice() else {
        return None;
    };
    let roots = capture["roots"]
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<BTreeSet<_>>>()?;
    let act = capture["act"].as_str()?;
    let q = match act {
        "goal_spec_query" => &capture["world"]["goal_spec_query"],
        "goal_ask" | "goal_simulate" => &capture["world"]["continuation"],
        _ => return None,
    };
    if t["schema"] != "this-turn/1"
        || t["projection_checked"] != true
        || t["proof"]["schema"] != "this-proof/1"
        || t["proof"]["digest"].as_str()?.is_empty()
        || t["prefix"].as_str()?.is_empty()
        || q["prefix"] != t["prefix"]
        || q["anchor"] != t["prefix"]
        || effect["kind"] != "episode"
        || effect["id"] != t["head"]
        || q["authority"] != false
        || q["effect"] != "read_only"
        || q["execution"] != "none"
        || roots.is_empty()
        || roots.len() != capture["roots"].as_array()?.len()
    {
        return None;
    }

    let read = |root: &str, proof: &Value| {
        roots.contains(root)
            && proof["version_record"] == t["prefix"]
            && proof["version_proof"]["known_holds"] == true
            && proof["version_proof"]["why"][0]["literal"] == "goal_version_available"
            && proof["version_proof"]["why"][0]["verdict"] == "follows"
            && proof["known_holds"] == true
            && proof["status"] == "consistent"
            && proof["why"].as_array().is_some_and(|why| {
                why.iter().any(|w| {
                    w["literal"] == "retained_goal_0"
                        && w["verdict"] == "follows"
                        && w["proved"] == true
                })
            })
    };
    if act == "goal_spec_query" {
        if q["result"]["status"] == "ambiguous_scope" {
            return (roots.len() > 1 && q["scope"].is_null() && q["read_proof"].is_null())
                .then_some(1);
        }
        return (q["scope_version"] == t["prefix"] && read(q["scope"].as_str()?, &q["read_proof"]))
            .then_some(0);
    }
    let b = &q["binding"];
    if b["schema"] != "dialogue-binding/1" {
        return None;
    }
    if act == "goal_simulate" {
        return (b["missing"].is_null()
            && q["base_version"] == t["prefix"]
            && read(q["root"].as_str()?, &q["proof"]))
        .then_some(0);
    }
    // A request for units or a missing quantity is also goal_ask.
    // Require two distinct eligible projects with native open witnesses.
    let proof = &b["forced"];
    if q["status"] != "referent"
        || b["missing"] != "referent"
        || proof["known_holds"] != true
        || proof["status"] != "consistent"
        || !q["root"].is_null()
    {
        return None;
    }
    let mut eligible = BTreeSet::new();
    for a in b["alternatives"]
        .as_array()?
        .iter()
        .filter(|a| a["eligible"] == true)
    {
        let root = a["root"].as_str()?;
        if !roots.contains(root) || a["version"] != t["prefix"] {
            return None;
        }
        eligible.insert(format!("referent_{}", root.get(..24)?));
    }
    let why = proof["why"].as_array()?;
    if eligible.len() < 2 || eligible.len() != why.len() {
        return None;
    }
    for w in why {
        if w["verdict"] != "open" || !eligible.remove(w["literal"].as_str()?) {
            return None;
        }
    }
    Some(1)
}

/// Capture the result at the actual production semantic entry point. The
/// operator can be selected later. Only the digest is projected by the monitor.
pub fn compose_observed(m: &mut Monitor, stamp: Stamp, input: &Value) -> Result<Value, String> {
    let output = crate::compose_semantics(input)?;
    m.publish(
        stamp,
        format!("{BRAIN}/1"),
        json!({"input":input,"output":output}),
    )?;
    Ok(output)
}

/// Execute the real experimental dialogue boundary with graph read-back.
/// The opaque turn digest binds request, effects and proof to the observation.
#[cfg(feature = "lab-dialogue")]
pub fn turn_observed(m: &mut Monitor, mut stamp: Stamp, input: &Value) -> Result<Value, String> {
    if input["op"] != "turn" || input["require_graph"] != true {
        return Err("graph-checked turn required".into());
    }
    let output = crate::lab_turn(input)?;
    let turn = &output["turn_receipt"];
    let head = turn["head"].as_str().ok_or("missing turn head")?;
    stamp.context = format!("{} / this-turn/1 {head}", stamp.context);
    let schema = format!("{IRIS}/1");
    let mut capture = json!({"turn":turn,"act":output["act"],"world":output["world"]});
    // A checked prefix can expose the identities of the previous dispatch
    // without publishing a conversation or its text. Other hosts retain the
    // original budget-only capture and digest.
    if m.discover(&schema)
        .any(|(s, access)| s.key == key(REFERENCE) && access.is_allowed())
    {
        if let Some((prior, history)) = input["records"].as_array().and_then(|r| r.split_last()) {
            if prior["digest"] == turn["prefix"]
                && matches!(
                    prior["body"]["act"].as_str(),
                    Some("multi_goal_dispatch" | "composite_goal" | "project_plan")
                )
                && output["tool_request"].is_null()
                && output["avatar_request"].is_null()
            {
                capture["roots"] = Value::Array(
                    history
                        .iter()
                        .rev()
                        .take_while(|r| r["body"]["kind"] == "directive")
                        .filter(|r| r["body"]["directive"]["kind"] == "interest")
                        .map(|r| r["digest"].clone())
                        .collect(),
                );
            }
        }
    }
    m.publish(stamp, schema, capture)?;
    Ok(output)
}

/// Read-only Iris introspection via the existing verified graph and native
/// formulation. The caller chooses a receipt within its authorized monitor.
#[cfg(feature = "lab-dialogue")]
pub fn iris_inspect(
    m: &Monitor,
    receipt: usize,
    records: &Value,
    graph: &Value,
) -> Result<Value, String> {
    let evidence = m.inspect_receipt(receipt).ok_or("unknown measurement")?;
    crate::cognitive_native::inspect_measurement(evidence, records, graph)
}
