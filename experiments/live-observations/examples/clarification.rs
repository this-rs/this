//! Independent control of the two sensor contracts, after the frozen #729 run.
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use this_brain::{
    lab_turn,
    monitor::{self, IRIS, REFERENCE, key},
};
use this_inert_generator::descent::{instrument::*, research::Policy};

#[derive(Deserialize)]
struct Protocol {
    prefixes: Vec<String>,
    train: Vec<Case>,
    held: Vec<Case>,
    negative: Vec<Case>,
    models: Vec<String>,
}

#[derive(Deserialize)]
struct Case(usize, String, u8, bool, bool, Option<i64>);

fn request(name: &str) -> Request {
    Request {
        instrument: key(name),
        parameter: 0,
        parents: vec![],
    }
}
impl Case {
    // All rivals see the same three descriptors, never the expected result,
    // act, answer, monitor reading or query text.
    fn prediction(&self) -> Test {
        let multiple = self.2 > 1;
        let elliptical = self.3;
        let named = self.4;
        Test {
            request: request(REFERENCE),
            predictions: vec![
                1,
                0,
                multiple.into(),
                elliptical.into(),
                (multiple && elliptical).into(),
                (multiple && !elliptical).into(),
                (multiple && !named).into(),
            ],
        }
    }
}

fn turn(prefix: &Value, text: &str) -> Value {
    json!({"op":"turn","records":prefix["records"],"require_graph":true,
        "actual_graph":prefix["graph"],"allow_public_research":false,"text":text})
}

fn run() -> Result<Value, String> {
    let p: Protocol =
        serde_json::from_str(include_str!("../clarification.json")).map_err(|e| e.to_string())?;
    let mut m = Monitor::new(vec![], 24, 6_000_000)?;
    monitor::register(&mut m, Capability::Allowed)?;
    monitor::register_reference(&mut m, Capability::Allowed)?;
    let init = lab_turn(&json!({"op":"inspect","records":[]}))?;
    let prefixes = p
        .prefixes
        .iter()
        .map(|text| lab_turn(&turn(&init, text)))
        .collect::<Result<Vec<_>, _>>()?;
    let cases: Vec<_> = p.train.iter().chain(&p.held).chain(&p.negative).collect();
    let mut observations = Vec::new();
    let mut objects = Vec::new();
    for (i, c) in cases.iter().enumerate() {
        let object = key(&format!("clarification/{}", i + 1));
        let stamp = Stamp {
            stream: object.id.clone(),
            object: object.clone(),
            context: "reference control".into(),
            epoch: 1,
            capture: i as u64 + 1,
            tick: 1,
            hz: 1,
        };
        let raw = monitor::turn_observed(&mut m, stamp, &turn(&prefixes[c.0], &c.1))?;
        let t = &raw["turn_receipt"];
        assert_eq!(t["prefix"], prefixes[c.0]["turn_receipt"]["head"]);
        observations
            .push(json!({"object":object,"act":raw["act"],"prefix":t["prefix"],"head":t["head"]}));
        objects.push(object);
    }
    let n = p.train.len();
    let id = m.diagnose_series(
        &objects[..n],
        Inquiry {
            objective: key("reference-policy"),
            causes: p.models,
            tests: p.train.iter().map(Case::prediction).collect(),
            policy: Policy::Adaptive,
            lambda: 1,
            units: 3,
            steps: 6_000_000,
            slice: 1_000_000,
        },
    )?;
    let diagnosis = m.explain(id).ok_or("missing diagnosis")?;
    let mut paid = BTreeMap::new();
    let mut selected = Vec::new();
    for r in diagnosis["support"].as_array().unwrap() {
        let rid = r.as_u64().unwrap() as usize;
        let key = m.receipt(rid).unwrap().origin.stamp.object.clone();
        selected.push(key.clone());
        paid.insert(key, rid);
    }
    let mut predictions = vec![None; cases.len()];
    if m.journal(id).is_ok() {
        for (i, c) in p.held.iter().enumerate() {
            predictions[n + i] = m.forecast(id, &objects[n + i], c.prediction())?;
        }
        m.replay(id)?;
    }
    let output = m
        .discover("iris.budget/1")
        .find(|(s, _)| s.key == key(REFERENCE))
        .unwrap()
        .0
        .output
        .clone();
    let mut held = [0; 3];
    let mut refusals = [0; 2];
    let mut disagreements = 0;
    for (i, c) in cases.iter().enumerate() {
        let object = &objects[i];
        let reference = match paid.get(object) {
            Some(&r) => r,
            None => m.observe(object, request(REFERENCE))?,
        };
        let budget = m.observe(object, request(IRIS))?;
        let read = |r| m.receipt(r).unwrap().reading.as_ref().ok().map(|v| v.value);
        let (actual, old) = (read(reference), read(budget));
        refusals[0] += usize::from(actual.is_none());
        refusals[1] += usize::from(old.is_none());
        if let (Some(a), Some(b)) = (actual, old) {
            disagreements += usize::from(a != i64::from(b == 2));
        }
        for r in [reference, budget] {
            assert_eq!(m.verify(r, 1), read(r).is_some());
        }
        let split = if i < n {
            "train"
        } else if i < n + p.held.len() {
            "held"
        } else {
            "negative"
        };
        if split == "held" {
            let rank = match (predictions[i], actual, c.5) {
                (Some(a), Some(b), Some(y)) if a == y && b == y => 0,
                (None, _, _) | (_, None, _) => 2,
                _ => 1,
            };
            held[rank] += 1;
        }
        let row = &mut observations[i];
        row["split"] = json!(split);
        row["prediction"] = json!(predictions[i]);
        row["annotation"] = json!(c.5);
        row["reference"] = json!(actual);
        row["budget"] = json!(old);
        row["sensor_match"] = json!(actual == c.5);
        let r = m.receipt(reference).unwrap();
        row["reference_proof"] = json!(r.proof);
        if let (Some(_), Some(y)) = (actual, c.5) {
            row["corroborated"] = json!(m.challenge(
                reference,
                Reference {
                    source: key("frozen-goal-annotations"),
                    origin: r.origin.clone(),
                    request: r.request.clone(),
                    output: output.clone(),
                    interval: [y, y],
                }
            )?);
        }
    }
    Ok(
        json!({"selection":diagnosis["status"],"models":diagnosis["remaining"],
        "units":diagnosis["debited_units"],"steps":diagnosis["steps"],"checks":diagnosis["checks"],
        "selected":selected, "history":diagnosis["history"],"post_check":m.explain(id).unwrap()["status"],
        "held_correct":held[0],"held_wrong":held[1],"held_abstain":held[2],
        "reference_refused":refusals[0],"budget_refused":refusals[1],
        "disagreements_on_shared":disagreements,"observations":observations}),
    )
}

fn main() -> Result<(), String> {
    println!("{}", run()?);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn precommitted_contrasts() -> Result<(), String> {
        let result = super::run()?;
        let rows = result["observations"].as_array().unwrap();
        assert_eq!(rows.len(), 12);
        assert!(rows.iter().all(|r| r["sensor_match"] == true), "{result}");
        assert_eq!(rows[0]["prefix"], rows[1]["prefix"]);
        assert_eq!(rows[0]["budget"], 2);
        assert!(rows[1]["budget"].is_null());
        assert_eq!(result["disagreements_on_shared"], 0);
        assert_eq!(result["held_correct"], 4);
        assert_eq!(result["reference_refused"], 3);
        assert_eq!(result["budget_refused"], 7);
        Ok(())
    }
}
