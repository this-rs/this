//! Mechanisms receive imposed parameters only. Separate readers bind
//! measurements and references after computing the forward predictions.
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use this_brain::monitor::{self as brain, key};
use this_inert_generator::descent::instrument::*;

pub struct Case {
    pub object: Key,
    pub predictions: Vec<i64>,
    pub oracle: BTreeMap<String, i64>,
}

pub struct Series {
    pub name: &'static str,
    pub mechanism: &'static str,
    pub models: &'static [&'static str],
    pub training: usize,
    pub cases: Vec<Case>,
}

pub fn uptake(p: &Value) -> Vec<i64> {
    let x = |k: &str| p[k].as_u64().unwrap() as f64;
    let phi = x("porosity_permille") / 1000.;
    let area = x("area_mm2") * phi;
    let front = x("absorbed_nl") / area;
    let free = area * (x("thickness_um") - front);
    let limit = x("available_nl").min(free);
    let rhs = x("permeability_nm2") * x("suction_pa") * x("duration_ms") / (1000. * phi);
    let drive = rhs / x("viscosity_upas");
    // Monotone bisection on the implicit step, independently of the
    // producer's floating-point step and its analytical quadratic oracle.
    let implicit = |d: f64| {
        let (mut l, mut r) = (0., free / area);
        for _ in 0..80 {
            let m = (l + r) / 2.;
            if m * (front + m) < d {
                l = m;
            } else {
                r = m;
            }
        }
        area * (l + r) / 2.
    };
    [
        0.,
        limit,
        (area * drive.sqrt()).min(limit),
        implicit(rhs / 1000.).min(limit),
        implicit(drive).min(limit),
        (area * ((front * front + 2. * drive).sqrt() - front)).min(limit),
        implicit(drive),
    ]
    .map(|v| v.round() as i64)
    .into()
}

fn offset(p: &Value) -> Vec<i64> {
    let d = p["level_offset_mm"].as_i64().unwrap();
    let base = p["mean_level_mm"].as_i64().unwrap();
    vec![0, d, -d, d.abs(), d.clamp(-1000, 1000), base + d]
}

pub fn physical(m: &mut Monitor, game: bool, frames: Option<&Path>) -> Result<Series, String> {
    let (name, schema, source, channels, mechanism, models, training, count) = if game {
        (
            "game",
            "this-game-partie/sea/v1",
            include_str!("../captures/game.jsonl"),
            &["surface_mm", "span_mm", "offset_mm", "elapsed_us"][..],
            "offset_mm",
            &[
                "none",
                "shift",
                "inverted",
                "magnitude",
                "clamped",
                "absolute-level",
            ][..],
            5,
            8,
        )
    } else {
        (
            "3d",
            "this-3d/porous/v1",
            include_str!("../captures/3d.jsonl"),
            &[
                "available_before",
                "absorbed_before",
                "available_after",
                "absorbed_after",
                "transferred",
                "capacity",
                "wet_depth",
            ][..],
            "transferred",
            &[
                "blocked",
                "instant",
                "dry-front",
                "fixed-viscosity",
                "implicit",
                "continuous",
                "infinite-supply",
            ][..],
            7,
            10,
        )
    };
    // A linked run consumes fresh producer output, only after requiring
    // byte parity with the checked-in captures for this fixed protocol.
    let fresh;
    let source = if let Some(dir) = frames {
        fresh = std::fs::read_to_string(dir.join(format!("{name}.jsonl")))
            .map_err(|e| e.to_string())?;
        if fresh != source {
            return Err(format!("changed producer output: {name}"));
        }
        fresh.as_str()
    } else {
        source
    };
    for &channel in channels {
        let unit = match channel {
            "wet_depth" => "µm",
            "elapsed_us" => "µs",
            _ if game => "mm",
            _ => "nL",
        };
        m.register_channel(
            Instrument {
                key: key(&format!("{name}.{channel}")),
                schema: schema.into(),
                domain: schema.into(),
                excludes: "physical field measurements, extrapolation beyond the model".into(),
                operator: "committed engine output".into(),
                input_ports: vec![],
                output: Axis {
                    phenomenon: channel.into(),
                    unit: unit.into(),
                    resolution: 1,
                    scale: 1,
                },
                parameter: [0, 0],
                kind: Kind::Measured,
                uncertainty: 0,
                cost: 1,
                max_age_ticks: 0,
            },
            Capability::Allowed,
            channel.into(),
        )?;
    }
    let mut cases = Vec::new();
    for (i, line) in source.lines().enumerate() {
        let mut v: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let oracle: BTreeMap<String, i64> = serde_json::from_value(
            v.as_object_mut()
                .ok_or("missing frame")?
                .remove("oracle")
                .ok_or("no reference")?,
        )
        .map_err(|e| e.to_string())?;
        let frame: Frame = serde_json::from_value(v).map_err(|e| e.to_string())?;
        if frame.capture != i as u64 + 1
            || !frame.object.starts_with(&format!("{name}/"))
            || channels.len() != oracle.len()
            || frame.readings.len() != oracle.len()
            || channels
                .iter()
                .any(|&k| !frame.readings.contains_key(k) || !oracle.contains_key(k))
        {
            return Err("unexpected capture contract".into());
        }
        let predictions = if game {
            offset(&frame.input)
        } else {
            uptake(&frame.input)
        };
        let object = m.publish_frame(schema.into(), frame)?;
        cases.push(Case {
            object,
            predictions,
            oracle,
        });
    }
    if cases.len() != count {
        return Err("truncated capture set".into());
    }
    Ok(Series {
        name,
        mechanism,
        models,
        training,
        cases,
    })
}

fn stamp(name: &str, index: usize) -> Stamp {
    let object = key(&format!("{name}/{index}"));
    Stamp {
        stream: object.id.clone(),
        object,
        context: "isolated in-process call".into(),
        epoch: 1,
        capture: index as u64,
        tick: 1,
        hz: 1,
    }
}

#[derive(Deserialize)]
struct Turn(i64, i64, bool, String, String);

pub fn turns(m: &mut Monitor) -> Result<(Series, Value, Value), String> {
    let mut cases = vec![];
    let mut outputs = vec![];
    let mut state = Value::Null;
    let turns: Vec<Turn> =
        serde_json::from_str(include_str!("../turns.json")).map_err(|e| e.to_string())?;
    assert_eq!(turns.len(), 10);
    for (i, Turn(cap, proposed, multiple, intent, query)) in turns.into_iter().enumerate() {
        let inclusive = i64::from(proposed <= cap);
        let predictions = vec![
            1,
            0,
            i64::from(proposed < cap),
            inclusive,
            i64::from(proposed / 100 <= cap / 100),
            if multiple { 2 } else { inclusive },
        ];
        let reference = if multiple {
            2
        } else {
            i64::from(cap - proposed >= 0)
        };
        let initial = this_brain::lab_turn(&json!({"op":"inspect","records":[]}))?;
        let a = this_brain::lab_turn(&json!({"op":"turn","records":[],"text":intent,
            "actual_graph":initial["graph"],"require_graph":true,"allow_public_research":false}))?;
        let t = stamp("iris", i + 1);
        let object = t.object.clone();
        let b = brain::turn_observed(
            m,
            t,
            &json!({"op":"turn","text":query,"records":a["records"],
            "require_graph":true,"actual_graph":a["graph"],"allow_public_research":false}),
        )?;
        assert!(b["tool_request"].is_null() && b["avatar_request"].is_null());
        outputs.push(json!({"object":object,"act":b["act"],"answer":b["text"],"query":b["world"]["goal_spec_query"],"receipt":b["turn_receipt"]}));
        cases.push(Case {
            object,
            predictions,
            oracle: BTreeMap::from([("budget".into(), reference)]),
        });
        state = b;
    }
    Ok((
        Series {
            name: "iris",
            mechanism: "budget",
            models: &[
                "always",
                "never",
                "strict",
                "inclusive",
                "whole-euro",
                "scope-aware",
            ],
            training: 6,
            cases,
        },
        json!(outputs),
        state,
    ))
}

// Additional application-facing semantic entry. No assumed real-world fact.
pub fn semantics(m: &mut Monitor) -> Result<(), String> {
    for (i, known) in [json!(["open_gate"]), json!(["!open_gate"]), json!([])]
        .into_iter()
        .enumerate()
    {
        let t = stamp("brain", i + 1);
        let object = t.object.clone();
        brain::compose_observed(
            m,
            t,
            &json!({"theory":{"known":known,"why":["open_gate"]},
          "forms":[{"literal":"open_gate","text":"Passage autorisé."},{"literal":"!open_gate","text":"Passage interdit."}]}),
        )?;
        let rid = m.observe(&object, request(brain::BRAIN))?;
        let expected = [1, 0, 2][i];
        assert!(corroborate(m, rid, expected)?);
    }
    Ok(())
}

/// Replace only the evaluation suffix in a separate run. The two policies
/// and all measurements in the original comparison remain unchanged.
pub fn rescue(m: &mut Monitor, frames: Option<&Path>) -> Result<Series, String> {
    let mut series = physical(m, true, frames)?;
    series.cases.truncate(series.training);
    let source = include_str!("../captures/rescue.jsonl");
    let bytes = if let Some(dir) = frames {
        std::fs::read_to_string(dir.join("rescue.jsonl")).map_err(|e| e.to_string())?
    } else {
        source.to_owned()
    };
    if bytes != source {
        return Err("changed Sauvetage capture".into());
    }
    let mut v: Value = serde_json::from_str(&bytes).map_err(|e| e.to_string())?;
    let oracle: BTreeMap<String, i64> = serde_json::from_value(
        v.as_object_mut()
            .ok_or("missing frame")?
            .remove("oracle")
            .ok_or("no reference")?,
    )
    .map_err(|e| e.to_string())?;
    let frame: Frame = serde_json::from_value(v).map_err(|e| e.to_string())?;
    if frame.object != "game/sauvetage"
        || frame.capture != 9
        || frame.tick != 120
        || !frame.readings.keys().eq(oracle.keys())
        || oracle.len() != 4
    {
        return Err("wrong scene or missing readings".into());
    }
    let predictions = offset(&frame.input);
    let object = m.publish_frame("this-game-partie/sea/v1".into(), frame)?;
    series.cases.push(Case {
        object,
        predictions,
        oracle,
    });
    Ok(series)
}

pub fn request(name: &str) -> Request {
    Request {
        instrument: key(name),
        parameter: 0,
        parents: vec![],
    }
}

pub fn corroborate(m: &mut Monitor, id: usize, value: i64) -> Result<bool, String> {
    let r = m.receipt(id).ok_or("missing receipt")?;
    let instrument = m
        .discover(&r.origin.schema)
        .find(|(s, _)| s.key == r.request.instrument)
        .ok_or("unregistered reading")?
        .0;
    let reference = Reference {
        source: key(&format!("reference/{}", r.origin.schema)),
        origin: r.origin.clone(),
        request: r.request.clone(),
        output: instrument.output.clone(),
        interval: [value; 2],
    };
    if !m.verify(id, r.cost) {
        return Err("unreproducible reading".into());
    }
    m.challenge(id, reference)
}
