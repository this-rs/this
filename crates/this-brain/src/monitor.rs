//! Optional host boundary for the live native monitor. No monitor, source,
//! grant or user-controlled projection is accepted from a dialogue JSON field.
use crate::descent::instrument::{Axis, Capability, Instrument, Key, Kind, Monitor, Stamp};
use serde_json::{Value, json};

pub const BRAIN: &str = "brain.semantic";
#[cfg(feature = "lab-dialogue")]
pub const IRIS: &str = "iris.budget";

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
    m.publish(
        stamp,
        format!("{IRIS}/1"),
        json!({"turn":turn,"act":output["act"],"world":output["world"]}),
    )?;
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
