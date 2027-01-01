//! Frozen cross-engine replay. Inputs originate from actual upstream runs.
//! No external command, file path or forecast enters the solver as a grant.
mod inputs;
#[path = "../../instruments/src/render.rs"]
mod render;
use inputs::Series;
use serde_json::{Value, json};
use std::path::Path;
use this_brain::monitor::{self as brain, key};
use this_inert_generator::descent::{instrument::*, research::Policy};

const SLICE: u64 = 1_000_000;
fn request(name: &str) -> Request {
    Request {
        instrument: key(name),
        parameter: 0,
        parents: vec![],
    }
}

fn corroborate(m: &mut Monitor, id: usize, value: i64) -> Result<bool, String> {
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

impl Series {
    fn test(&self, index: usize) -> Test {
        Test {
            request: request(&format!("{}.{}", self.name, self.mechanism)),
            predictions: self.cases[index].predictions.clone(),
        }
    }

    fn study(&self, m: &mut Monitor, policy: Policy, negative: bool) -> Result<usize, String> {
        let mut tests: Vec<_> = (0..self.training).map(|i| self.test(i)).collect();
        let objects: Vec<_> = self
            .cases
            .iter()
            .take(self.training)
            .map(|c| c.object.clone())
            .collect();
        let mut causes: Vec<_> = self.models.iter().map(|s| s.to_string()).collect();
        if negative {
            causes.truncate(2);
            for t in &mut tests {
                t.predictions.truncate(2);
            }
        }
        m.diagnose_series(
            &objects,
            Inquiry {
                objective: key(&format!(
                    "{}/{}",
                    self.name,
                    if negative { "omission" } else { "mechanism" }
                )),
                causes,
                tests,
                policy,
                lambda: 1,
                units: 3,
                steps: 6 * SLICE,
                slice: SLICE,
            },
        )
    }

    fn run(&self, m: &mut Monitor, policy: Policy) -> Result<Value, String> {
        let id = self.study(m, policy, false)?;
        let diagnosis = m.explain(id).ok_or("missing trace")?;
        let mut support = std::collections::BTreeMap::new();
        for r in diagnosis["support"].as_array().unwrap() {
            let rid = r.as_u64().unwrap() as usize;
            let name = &m.receipt(rid).unwrap().origin.stamp.object.id;
            assert!(support.insert(name.clone(), rid).is_none());
        }
        // Selection is finished. Freeze every forecast before evaluating
        // any reserved receipt. No measured output is passed to the models.
        let mut predictions = vec![None; self.cases.len()];
        if m.journal(id).is_ok() {
            for (i, c) in self.cases.iter().enumerate().skip(self.training) {
                predictions[i] = m.forecast(id, &c.object, self.test(i))?;
            }
        }
        let mut forecasts = vec![];
        let (mut verified, mut refused, mut conflicts) = (0, 0, 0);
        let mut counters = [0u32; 3];
        for (i, c) in self.cases.iter().enumerate() {
            for (channel, &expected) in &c.oracle {
                let target = channel == self.mechanism;
                // Do not pay again for a selected reading.
                let rid = match support.get(&c.object.id) {
                    Some(&r) if target => r,
                    _ => m.observe(&c.object, request(&format!("{}.{channel}", self.name)))?,
                };
                let actual = m
                    .receipt(rid)
                    .unwrap()
                    .reading
                    .as_ref()
                    .ok()
                    .map(|r| r.value);
                let agrees = if actual.is_none() {
                    refused += 1;
                    false
                } else if corroborate(m, rid, expected)? {
                    verified += 1;
                    true
                } else {
                    conflicts += 1;
                    false
                };
                if i >= self.training && target {
                    let before = m.remaining();
                    let reviewed = if agrees && m.journal(id).is_ok() {
                        m.review_receipt(id, rid)?
                    } else {
                        None
                    };
                    assert_eq!(before, m.remaining());
                    let result = match (predictions[i], actual) {
                        (_, None) | (None, _) => {
                            counters[2] += 1;
                            "abstain"
                        }
                        (Some(p), Some(y)) if p == y && agrees => {
                            counters[0] += 1;
                            "correct"
                        }
                        _ => {
                            counters[1] += 1;
                            "wrong"
                        }
                    };
                    forecasts.push(json!({"object":c.object,"receipt":rid,"prediction":predictions[i],"observed":actual,"oracle":expected,
                        "result":result,"review":reviewed}));
                }
            }
        }
        let after = m.explain(id).unwrap();
        if m.journal(id).is_ok() {
            assert_eq!(m.replay(id)?.checkpoint()?, m.journal(id)?.checkpoint()?);
        }
        Ok(
            json!({"series":self.name,"policy":policy,"diagnosis":id,"selection":diagnosis["status"],
            "selected":diagnosis["support"],"survivors":diagnosis["remaining"],"units":diagnosis["debited_units"],
            "steps":diagnosis["steps"],"checks":diagnosis["checks"],"forecast":forecasts,
            "correct":counters[0],"wrong":counters[1],"abstain":counters[2],"verified":verified,"refused":refused,
            "conflicts":conflicts,"qualified":after["qualified"],"status":after["status"]}),
        )
    }
}

fn save(out: &Path, name: &str, v: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec(v).map_err(|e| e.to_string())?;
    std::fs::write(out.join(name), bytes).map_err(|e| e.to_string())
}

fn scene(out: &Path, frames: Option<&Path>, baseline: &Value, state: &Value) -> Result<(), String> {
    let mut monitor = Monitor::new(vec![], 32, 6 * SLICE)?;
    let series = inputs::rescue(&mut monitor, frames)?;
    let result = series.run(&mut monitor, Policy::Adaptive)?;
    let view = monitor.view();
    let prefix = |d: &Value| {
        d["journal"]["events"]
            .as_array()
            .unwrap()
            .iter()
            .take_while(|e| e.get("Acquire").is_some())
            .cloned()
            .collect::<Vec<_>>()
    };
    let original = &baseline["diagnoses"][1];
    let replayed = &view["diagnoses"][0];
    assert_eq!(original["journal"]["study"], replayed["journal"]["study"]);
    assert_eq!(prefix(original), prefix(replayed));
    let rid = result["forecast"][0]["receipt"]
        .as_u64()
        .ok_or("missing scene receipt")? as usize;
    let iris = brain::iris_inspect(&monitor, rid, &state["records"], &state["graph"])?;
    assert_eq!(iris["world"]["receipt"], view["receipts"][rid]);
    save(out, "rescue.json", &view)?;
    save(out, "rescue-result.json", &result)?;
    save(out, "rescue-iris.json", &iris["world"])?;
    Ok(())
}

fn run(out: &Path, policy: Policy, frames: Option<&Path>) -> Result<Value, String> {
    let mut m = Monitor::new(vec![], 128, 24 * SLICE)?;
    brain::register(&mut m, Capability::Allowed)?;
    let porous = inputs::physical(&mut m, false, frames)?;
    let game = inputs::physical(&mut m, true, frames)?;
    let (iris, turns, state) = inputs::turns(&mut m)?;
    let mut results = vec![];
    for s in [&porous, &game, &iris] {
        results.push(s.run(&mut m, policy)?);
    }
    inputs::semantics(&mut m)?;
    let negative = porous.study(&mut m, policy, true)?;
    let omission = m.explain(negative).ok_or("absent negative control")?;
    assert_eq!(omission["status"], "Contradiction");
    assert_eq!(m.replay(negative)?.live(0), Some([].as_slice()));
    let view = m.view();
    let mut answers = vec![];
    let receipts = view["receipts"].as_array().unwrap();
    let before = m.remaining();
    for (i, r) in receipts.iter().enumerate() {
        let result = brain::iris_inspect(&m, i, &state["records"], &state["graph"])?;
        assert_eq!(result["records"], state["records"]);
        assert_eq!(result["world"]["receipt"], *r);
        assert_eq!(result["world"]["row"], view["rows"][i]);
        answers.push(json!({"id":i,"actor":result["self"]["name"],"answer":result["text"],"evidence":result["world"]}));
    }
    assert_eq!(before, m.remaining());
    if policy == Policy::Adaptive {
        scene(out, frames, &view, &state)?;
        std::fs::write(out.join("monitor.html"), render::html(&view)).map_err(|e| e.to_string())?;
        save(out, "monitor.json", &view)?;
        save(out, "iris.json", &json!(answers))?;
        save(out, "turns.json", &turns)?;
        // Expire one purchased observation and re-read it across hosts.
        let rid = results[0]["selected"][0].as_u64().ok_or("no support")? as usize;
        let stamp = m.receipt(rid).unwrap().origin.stamp.clone();
        let other = m.explain(1);
        m.advance(&stamp.object, stamp.tick + 1)?;
        assert!(m.journal(0).is_err());
        assert_eq!(m.explain(1), other);
        m.replay(1)?;
        let old = brain::iris_inspect(&m, rid, &state["records"], &state["graph"])?;
        assert_eq!(old["world"]["row"]["status"], "Invalidated");
        assert_eq!(old["world"]["receipt"], receipts[rid]);
        let withdrawn = m.view();
        assert_eq!(view["receipts"], withdrawn["receipts"]);
        save(out, "withdrawn.json", &withdrawn)?;
        save(out, "withdrawn-iris.json", &old["world"])?;
    } else {
        save(out, "fixed.json", &view)?;
    }
    Ok(
        json!({"policy":policy,"series":results,"receipts":receipts.len(),"omission":omission["status"],
       "units_left":view["units_left"],"steps_left":view["steps_left"]}),
    )
}

fn main() -> Result<(), String> {
    let dir = std::env::args_os()
        .nth(1)
        .ok_or("provide an empty output directory")?;
    let out = Path::new(&dir);
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    if std::fs::read_dir(out)
        .map_err(|e| e.to_string())?
        .next()
        .is_some()
    {
        return Err("nonempty output directory".into());
    }
    let frames = std::env::args_os().nth(2).map(std::path::PathBuf::from);
    let summary = json!([
        run(out, Policy::Adaptive, frames.as_deref())?,
        run(out, Policy::Fixed, frames.as_deref())?
    ]);
    save(out, "summary.json", &summary)?;
    println!("{summary}");
    Ok(())
}
