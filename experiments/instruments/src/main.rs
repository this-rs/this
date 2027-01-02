//! Offline host for the shared native monitor. No renderer or user data.
mod approximation;
mod material;
mod render;
mod skin;
#[cfg(test)]
mod uptake;
mod voice;
use serde_json::{Value, json};
use std::io::Write;
use this_agent::cause::{Observation, Standing, standing};
use this_brain::clock::{CapturedTime, StreamEpoch, Time, map};
use this_inert_generator::descent::{instrument::*, research::Policy};
use this_physics::{Session, State};

struct Check {
    id: &'static str,
    unit: &'static str,
    operator: &'static str,
    kind: Kind,
    cost: u32,
    uncertainty: u32,
}
struct Fixture {
    name: &'static str,
    input: Value,
    expected: Vec<i64>,
}
struct Suite {
    id: &'static str,
    validity: &'static str,
    checks: Vec<Check>,
    fixtures: Vec<Fixture>,
    measure: fn(&Value, usize) -> Result<i64, String>,
}
const SLICE: u64 = 1_000_000;
fn key(id: &str) -> Key {
    Key {
        id: id.into(),
        version: 1,
    }
}
fn stamp(object: Key, sequence: u64) -> Stamp {
    let t = CapturedTime::new(
        StreamEpoch {
            stream_id: 17,
            epoch: 1,
        },
        sequence,
        Time::new(sequence.into(), 50).unwrap(),
    );
    let hz = 8000;
    let offset = map(t.offset(), hz).unwrap();
    assert_eq!(offset.error_ticks().numerator(), 0);
    Stamp {
        object,
        context: "isolated v1 replay".into(),
        stream: t.epoch().stream_id.to_string(),
        epoch: t.epoch().epoch,
        capture: t.capture_id(),
        tick: offset.nearest().try_into().unwrap(),
        hz: hz as u64,
    }
}
fn request(instrument: Key) -> Request {
    Request {
        instrument,
        parameter: 0,
        parents: vec![],
    }
}

impl Suite {
    fn spec(&self, i: usize) -> Instrument {
        let c = &self.checks[i];
        let name = format!("{}.{}", self.id, c.id);
        Instrument {
            key: key(&name),
            schema: self.id.into(),
            domain: self.validity.into(),
            excludes: "Other sampling contracts and unobserved human judgements".into(),
            operator: c.operator.into(),
            input_ports: vec![],
            output: Axis {
                phenomenon: name,
                unit: c.unit.into(),
                scale: 1,
                resolution: 1,
            },
            parameter: [0, 0],
            kind: c.kind,
            uncertainty: c.uncertainty,
            cost: c.cost,
            max_age_ticks: 8000,
        }
    }
    fn goals(&self, limits: Vec<(i64, i64)>) -> Vec<Goal> {
        assert_eq!(self.checks.len(), limits.len());
        limits
            .into_iter()
            .enumerate()
            .map(|(i, (lo, hi))| {
                let s = self.spec(i);
                Goal {
                    objective: key(&format!("frozen/{}", s.key.id)),
                    instrument: s.key,
                    output: s.output,
                    acceptable: [lo, hi],
                }
            })
            .collect()
    }
    fn bind(&self, m: &mut Monitor) -> Result<(), String> {
        for i in 0..self.checks.len() {
            let op = self.measure;
            m.register(self.spec(i), Capability::Allowed, move |input, _, _| {
                op(input, i)
            })?;
        }
        Ok(())
    }
    fn inquiry(&self, policy: Policy) -> Inquiry {
        Inquiry {
            objective: key(self.id),
            causes: self.fixtures.iter().map(|x| x.name.into()).collect(),
            tests: (0..self.checks.len())
                .map(|i| Test {
                    request: request(self.spec(i).key),
                    predictions: self.fixtures.iter().map(|x| x.expected[i]).collect(),
                })
                .collect(),
            policy,
            lambda: 1,
            units: 3,
            steps: 6 * SLICE,
            slice: SLICE,
        }
    }
    fn trial(&self, case: usize, policy: Policy, full: bool) -> Result<Value, String> {
        let obj = key("blind");
        let fixture = &self.fixtures[case];
        // No limits, reference labels or fault name in the selection inputs.
        let mut m = Monitor::new(vec![], 3, 6 * SLICE)?;
        self.bind(&mut m)?;
        m.publish(stamp(obj.clone(), 1), self.id.into(), fixture.input.clone())?;
        let ask = self.inquiry(policy);
        let id = m.diagnose(&obj, ask.clone())?;
        let mut report = m.explain(id).unwrap();
        let recovered = m.replay(id)?;
        let live = recovered.live(0).unwrap();
        let mut observations = vec![];
        let mut trace = vec![];
        for (rid, (_, round)) in recovered.rounds().enumerate() {
            let receipt = m.receipt(rid).unwrap();
            assert!(m.verify(rid, 1));
            let reading = receipt.reading.as_ref().unwrap().value;
            assert_eq!(reading, fixture.expected[round.probe]);
            observations.push(Observation {
                portee: obj.id.clone(),
                compatibles: self
                    .fixtures
                    .iter()
                    .filter(|f| f.expected[round.probe] == reading)
                    .map(|f| f.name.into())
                    .collect(),
            });
            trace.push(json!([
                self.checks[round.probe].id,
                reading,
                round.before.len(),
                round.after.len()
            ]));
        }
        for (i, cause) in ask.causes.iter().enumerate() {
            let verdict = standing(cause, &obj.id, &ask.causes, &observations, &[]);
            assert_eq!(verdict == Standing::Proven, live == [i]);
            assert_eq!(verdict == Standing::Contradicted, !live.contains(&i));
        }
        assert_eq!(m.remaining(), recovered.remaining());
        let outcome = match live {
            [k] if *k == case => "identified",
            [_] => "wrong",
            [] => "contradiction",
            _ => "abstain",
        };
        let mut result = json!({"domain":self.id,"case":fixture.name,"policy":policy,"outcome":outcome,
            "units":3-m.remaining().0,"steps":report["steps"],"checks":report["checks"],
            "status":report["status"],"remaining":report["remaining"],"trace":trace});
        if full {
            result["monitor"] = m.view();
            result["diagnosis"] = report["id"].take();
        }
        Ok(result)
    }

    fn qualify(&self, m: &mut Monitor, index: usize, sequence: u64) -> Result<(), String> {
        let fixture = &self.fixtures[index];
        let obj = key(&format!("{}/{}", self.id, fixture.name));
        m.publish(
            stamp(obj.clone(), sequence),
            self.id.into(),
            fixture.input.clone(),
        )?;
        for (i, &expected) in fixture.expected.iter().enumerate() {
            let s = self.spec(i);
            let request = request(s.key);
            let id = m.observe(&obj, request.clone())?;
            assert!(m.verify(id, s.cost));
            assert_eq!(
                m.receipt(id).unwrap().reading.as_ref().unwrap().value,
                expected
            );
            assert!(m.challenge(
                id,
                Reference {
                    source: key(&format!("oracle/{}", self.id)),
                    origin: m.origin(&obj.id).unwrap().clone(),
                    request,
                    output: s.output,
                    interval: [expected, expected]
                }
            )?);
        }
        Ok(())
    }
}

fn monitor(suites: &[Suite]) -> Result<Monitor, String> {
    let goals = suites
        .iter()
        .zip([skin::limits(), material::limits(), voice::limits()])
        .flat_map(|(s, l)| s.goals(l))
        .collect();
    let mut m = Monitor::new(goals, 300, 30 * SLICE)?;
    let mut seq = 0;
    for s in suites {
        s.bind(&mut m)?;
        for i in 0..s.fixtures.len() {
            seq += 1;
            s.qualify(&mut m, i, seq)?
        }
    }
    // This physics witness returns an actual native Report from #726.
    let ask = this_physics::Request {
        state: State::Orbit { compactness: 0.1 },
        tolerance: 1e-10,
        max_cost: 4096,
    };
    let physics = ask.solve(&mut Session::default(), SLICE)?;
    assert!(physics.verify(ask, SLICE));
    let report = physics.report();
    let obj = key("solver/orbit");
    m.publish_report(stamp(obj.clone(), seq + 1), report.snapshot(), report)?;
    for name in ["search", "proposal", "proof", "checks"] {
        m.register_counter(name, Capability::Allowed)?;
        let id = m.observe(&obj, request(counter(name)?.key))?;
        assert!(m.verify(id, 1));
    }
    // Absent listener assessment. Never substitute technical audio for a panel.
    let mut human = suites[2].spec(0);
    human.key = key("voice.naturalness");
    human.domain = "independent listening panel, not collected".into();
    human.operator = "unavailable".into();
    human.output.phenomenon = "human naturalness".into();
    human.output.unit = "panel response".into();
    m.register(human, Capability::Unknown, |_, _, _| {
        Err("no listeners".into())
    })?;
    // Independent live traces. Expire one capture only.
    for (i, s) in suites.iter().enumerate() {
        let obj = key(&format!("live/{}", s.id));
        let capture = stamp(obj.clone(), seq + 2 + i as u64);
        let tick = capture.tick;
        m.publish(capture, s.id.into(), s.fixtures[0].input.clone())?;
        let id = m.diagnose(&obj, s.inquiry(Policy::Adaptive))?;
        m.replay(id)?;
        if i == 0 {
            m.advance(&obj, tick + 8001)?;
            assert!(m.journal(id).is_err());
            let refused = m.observe(&obj, request(s.spec(0).key))?;
            assert_eq!(m.status(refused), Status::Refused);
        }
    }
    // A conflicting external channel on the material object must not
    // change the voice conclusion or erase the expired skin trace.
    let id = m.explain(1).unwrap()["support"][0].as_u64().unwrap() as usize;
    let r = m.receipt(id).unwrap();
    let spec = m
        .discover("material")
        .find(|(s, _)| s.key == r.request.instrument)
        .unwrap()
        .0;
    let wrong = r.reading.as_ref().unwrap().value + 1;
    let contrary = Reference {
        source: key("injected-channel"),
        origin: r.origin.clone(),
        request: r.request.clone(),
        output: spec.output.clone(),
        interval: [wrong; 2],
    };
    let voice = m.explain(2);
    assert!(!m.challenge(id, contrary)?);
    assert!(m.journal(1).is_err());
    assert_eq!(m.explain(2), voice);
    m.replay(2)?;
    approximation::run(&mut m)?;
    Ok(m)
}

fn suites() -> [Suite; 3] {
    [skin::suite(), material::suite(), voice::suite()]
}
fn main() -> Result<(), String> {
    let args = std::env::args().nth(1);
    let suites = suites();
    if let Some("--monitor" | "--html") = args.as_deref() {
        let view = monitor(&suites)?.view();
        let output = if args.as_deref() == Some("--html") {
            render::html(&view)
        } else {
            view.to_string()
        };
        return std::io::stdout()
            .write_all(output.as_bytes())
            .map_err(|e| e.to_string());
    }
    for s in suites {
        for case in 0..s.fixtures.len() {
            for p in [Policy::Adaptive, Policy::Fixed] {
                println!("{}", s.trial(case, p, args.as_deref() == Some("--full"))?);
            }
        }
    }
    Ok(())
}

#[test]
fn shared_snapshot_preserves_local_regressions_and_missing_controls() -> Result<(), String> {
    let m = monitor(&suites())?;
    let snapshot = m.view();
    let rows = snapshot["rows"].as_array().unwrap();
    let row = |object: &str, instrument: &str| {
        rows.iter()
            .find(|r| r["object"] == object && r["instrument"] == instrument)
            .unwrap()
    };
    let intact = row("skin/intact", "skin.variation");
    let smooth = row("skin/smoothed", "skin.variation");
    assert_eq!(intact["value"], 1920);
    assert_eq!(smooth["value"], 0);
    assert_eq!(smooth["decision"], "Pass");
    let lost = row("skin/smoothed", "skin.pit_density");
    assert_eq!(lost["goal"], row("skin/intact", "skin.pit_density")["goal"]);
    assert_eq!(lost["decision"], "Reject");
    assert_eq!(row("skin/lattice", "skin.grid_peak")["decision"], "Reject");
    assert_eq!(
        row("material/buoy-absorbs", "material.storage-balance")["decision"],
        "Pass"
    );
    assert_eq!(
        row("material/buoy-absorbs", "material.uptake-error")["decision"],
        "Reject"
    );
    assert_eq!(
        row("voice/control", "voice.naturalness")["status"],
        "Unknown"
    );
    for r in rows {
        if r["status"] != "Measured" {
            assert_ne!(r["decision"], "Pass");
        }
        if r["status"] == "Unknown" {
            assert!(r["value"].is_null() && r["receipt"].is_null());
        }
    }
    for status in ["Measured", "Estimated", "Unknown", "Invalidated", "Refused"] {
        assert!(rows.iter().any(|r| r["status"] == status));
    }
    for i in [0, 1] {
        assert_eq!(snapshot["diagnoses"][i]["status"], "Invalidated");
    }
    assert_eq!(snapshot["diagnoses"][2]["status"], "Conditional");
    let html = render::html(&snapshot);
    assert_eq!(html.matches("scope=\"row\"").count(), rows.len());
    assert!(html.contains("Limites [600, 900]"));
    Ok(())
}
