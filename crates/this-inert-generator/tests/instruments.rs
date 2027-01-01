#![cfg(feature = "composition")]
use serde_json::{Value, json};
use this_inert_generator::descent::{
    composition::{Part, Problem, Session, Variant},
    instrument::*,
    research::Policy,
};

const SLICE: u64 = 1_000_000;
fn key(id: &str) -> Key {
    Key {
        id: id.into(),
        version: 1,
    }
}
fn stamp(id: &str) -> Stamp {
    Stamp {
        object: key(id),
        context: "test".into(),
        stream: "scene".into(),
        epoch: 2,
        capture: 17,
        tick: 10,
        hz: 50,
    }
}
fn spec(id: &str) -> Instrument {
    Instrument {
        key: key(id),
        schema: "mm/v1".into(),
        domain: "signed displacement".into(),
        excludes: "rotation".into(),
        operator: "read x".into(),
        input_ports: vec![],
        output: Axis {
            phenomenon: "offset".into(),
            unit: "mm".into(),
            scale: 1,
            resolution: 1,
        },
        parameter: [0, 0],
        kind: Kind::Measured,
        uncertainty: 0,
        cost: 1,
        max_age_ticks: 3,
    }
}
fn read(v: &Value, _: i64, _: &[Raw]) -> Result<i64, String> {
    v.as_i64().ok_or("not a displacement".into())
}
fn query(id: &str) -> Request {
    Request {
        instrument: key(id),
        parameter: 0,
        parents: vec![],
    }
}
fn goal(id: &str) -> Goal {
    Goal {
        objective: key("safety"),
        instrument: key(id),
        output: spec(id).output,
        acceptable: [1, 3],
    }
}
fn reference(m: &Monitor, i: usize, x: i64) -> Reference {
    let r = m.receipt(i).unwrap();
    Reference {
        source: key("independent"),
        request: r.request.clone(),
        origin: r.origin.clone(),
        output: spec("x").output,
        interval: [x, x],
    }
}
fn rig(units: u32) -> Monitor {
    let mut m = Monitor::new(
        vec![goal("x"), goal("proxy"), goal("uncertain")],
        units,
        12 * SLICE,
    )
    .unwrap();
    m.register(spec("x"), Capability::Allowed, read).unwrap();
    for id in ["a", "b"] {
        m.publish(stamp(id), "mm/v1".into(), json!(2)).unwrap();
    }
    m
}
fn ask(tests: Vec<Test>) -> Inquiry {
    Inquiry {
        objective: key("offset"),
        causes: vec!["left".into(), "still".into(), "right".into()],
        tests,
        policy: Policy::Adaptive,
        lambda: 1,
        units: 2,
        steps: 4 * SLICE,
        slice: SLICE,
    }
}
fn experiment(id: &str) -> Test {
    Test {
        request: query(id),
        predictions: vec![-2, 0, 2],
    }
}

#[test]
fn no_pass_before_reference_or_on_proxy_uncertainty_or_wrong_identity() -> Result<(), String> {
    let mut m = rig(8);
    assert_eq!(m.status(0), Status::Unknown);
    assert_eq!(m.decision(0), Decision::Hold);
    let id = m.observe(&key("a"), query("x"))?;
    assert_eq!(m.decision(id), Decision::Hold);
    let valid = reference(&m, id, 2);
    let mut wrong = valid.clone();
    wrong.origin.stamp.capture += 1;
    assert!(m.challenge(id, wrong).is_err());
    let mut wrong = valid.clone();
    wrong.output.unit = "m".into();
    assert!(m.challenge(id, wrong).is_err());
    let mut weak = valid.clone();
    weak.interval = [-20, 20];
    weak.source = key("weak");
    assert!(m.challenge(id, weak)?);
    assert_eq!(m.decision(id), Decision::Hold);
    assert!(m.challenge(id, valid.clone())?);
    assert!(m.challenge(id, valid).is_err());
    assert_eq!(m.decision(id), Decision::Pass);
    for (name, kind, radius) in [
        ("proxy", Kind::Estimated, 0),
        ("uncertain", Kind::Measured, 2),
    ] {
        let mut s = spec(name);
        s.kind = kind;
        s.uncertainty = radius;
        m.register(s, Capability::Allowed, read)?;
        let i = m.observe(&key("a"), query(name))?;
        assert!(m.challenge(i, reference(&m, i, 2))?);
        assert_eq!(m.decision(i), Decision::Hold);
        let mut derived = spec(&format!("child-{name}"));
        derived.input_ports.push(spec(name).output);
        let mut q = query(&derived.key.id);
        q.parents.push(i);
        m.register(derived, Capability::Allowed, |_, _, _| {
            panic!("promoted uncertain input")
        })?;
        let refused = m.observe(&key("a"), q)?;
        assert_eq!(m.status(refused), Status::Refused);
    }
    Ok(())
}

#[test]
fn shared_parents_are_charged_once_and_disputes_reach_only_their_consumers() -> Result<(), String> {
    let mut m = rig(16);
    let mut derived = spec("sum");
    derived.input_ports = vec![spec("x").output; 2];
    derived.operator = "sum".into();
    m.register(derived, Capability::Allowed, |_, _, p| {
        Ok(p[0].value + p[1].value)
    })?;
    let x = m.observe(&key("a"), query("x"))?;
    let y = m.observe(&key("b"), query("x"))?;
    let mut sum = query("sum");
    sum.parents = vec![x, y];
    let wrong = m.observe(&key("a"), sum.clone())?;
    assert_eq!(m.status(wrong), Status::Refused);
    sum.parents = vec![x, x];
    let child = m.observe(&key("a"), sum.clone())?;
    assert!(!m.verify(child, 1));
    assert!(m.verify(child, 2));
    sum.parents = vec![x, child];
    let grandchild = m.observe(&key("a"), sum)?;
    assert!(m.verify(grandchild, 3));
    let local = m.diagnose(&key("a"), ask(vec![experiment("x")]))?;
    let unrelated = m.diagnose(&key("b"), ask(vec![experiment("x")]))?;
    let other = m.explain(unrelated);
    let original = m.receipt(x).unwrap().clone();
    assert!(!m.challenge(x, reference(&m, x, 12))?);
    for i in [x, child, grandchild] {
        assert_eq!(m.status(i), Status::Invalidated);
        assert!(!m.verify(i, 10));
    }
    assert!(m.journal(local).is_err());
    assert_eq!(m.explain(local).unwrap()["remaining"], json!([]));
    assert_eq!(m.receipt(x), Some(&original));
    assert_eq!(m.explain(unrelated), other);
    assert!(m.replay(unrelated).is_ok());
    let retry = m.observe(&key("a"), query("x"))?;
    assert_eq!(m.status(retry), Status::Refused);
    Ok(())
}

#[test]
fn expiry_is_local_and_epochs_cannot_be_rewound() -> Result<(), String> {
    let mut m = rig(8);
    let mut slow = spec("slow");
    slow.max_age_ticks = 100;
    m.register(slow, Capability::Allowed, read)?;
    let a = m.diagnose(&key("a"), ask(vec![experiment("x")]))?;
    let b = m.diagnose(&key("a"), ask(vec![experiment("slow")]))?;
    m.advance(&key("a"), 13)?;
    assert!(m.replay(a).is_ok());
    m.advance(&key("a"), 14)?;
    assert!(m.replay(a).is_err());
    assert!(m.replay(b).is_ok());
    assert!(m.advance(&key("a"), 11).is_err());
    let mut t = stamp("a");
    t.object.version += 1;
    assert!(m.publish(t.clone(), "mm/v1".into(), json!(3)).is_err());
    t.epoch += 1;
    t.tick = 0;
    m.publish(t, "mm/v1".into(), json!(3))?;
    assert!(m.replay(b).is_err());
    assert!(m.observe(&key("a"), query("x")).is_err());
    Ok(())
}

#[test]
fn tool_extension_and_resource_limits_do_not_grant_capabilities() -> Result<(), String> {
    let mut m = rig(2);
    for (id, status) in [
        ("denied", Capability::Denied),
        ("pending", Capability::Unknown),
    ] {
        m.register(spec(id), status, |_, _, _| panic!("no grant"))?;
        let i = m.observe(&key("a"), query(id))?;
        assert_eq!(m.status(i), Status::Refused);
        assert_eq!(m.receipt(i).unwrap().cost, 0);
    }
    let mut expensive = spec("expensive");
    expensive.cost = 3;
    m.register(expensive, Capability::Allowed, |_, _, _| panic!("budget"))?;
    assert!(m.register(spec("x"), Capability::Allowed, read).is_err());
    let mut q = query("x");
    q.parameter = 1;
    let refused = m.observe(&key("a"), q)?;
    assert_eq!(m.status(refused), Status::Refused);
    let mut constant = experiment("x");
    constant.predictions.fill(2);
    let mut budget = ask(vec![
        constant.clone(),
        experiment("expensive"),
        experiment("pending"),
    ]);
    budget.units = 1;
    let first = m.diagnose(&key("a"), budget)?;
    let report = m.explain(first).unwrap();
    assert_eq!(report["status"], "Ambiguous");
    assert_eq!(report["discriminators"][0]["affordable"], false);
    assert_eq!(report["unavailable"].as_array().unwrap().len(), 1);
    // New kernel and signatures, same Journal and same access gate.
    m.register(spec("new"), Capability::Allowed, read)?;
    let last = m.diagnose(&key("a"), ask(vec![constant, experiment("new")]))?;
    let j = m.replay(last)?;
    assert_eq!(j.rounds().next().unwrap().1.probe, 1);
    assert_eq!(j.live(0), Some(&[2][..]));
    assert_eq!(m.remaining(), (0, 8 * SLICE));
    let blocked = m.observe(&key("a"), query("new"))?;
    assert_eq!(m.status(blocked), Status::Refused);
    Ok(())
}

#[test]
fn no_refund_or_invented_counter_after_failure() -> Result<(), String> {
    let mut m = rig(3);
    m.register(spec("fails"), Capability::Allowed, |_, _, _| {
        Err("lost channel".into())
    })?;
    let failed = m.diagnose(&key("a"), ask(vec![experiment("fails")]))?;
    let report = m.explain(failed).unwrap();
    assert_eq!(report["status"], "Refused");
    assert!(report["steps"].is_null());
    assert_eq!(report["reserved_steps"], 2 * SLICE);
    assert_eq!(m.remaining(), (2, 10 * SLICE));
    assert!(m.journal(failed).is_err());
    Ok(())
}

#[test]
fn cold_proof_detects_counter_tampering() -> Result<(), String> {
    let mut m = rig(3);
    let spec = counter("checks")?;
    assert!(m.register(spec.clone(), Capability::Allowed, read).is_err());
    m.register_counter("checks", Capability::Allowed)?;
    let p = Problem {
        id: "rig".into(),
        parts: vec![Part {
            id: "sensor".into(),
            revision: 1,
            scale: 0,
            kind: "mm".into(),
            inputs: Default::default(),
            options: vec![Variant {
                tool: "read".into(),
                value: "x".into(),
                cost: 1,
            }],
        }],
        ..Problem::default()
    };
    let r = Session::default().solve(&p, SLICE)?;
    let mut wrong = r.clone();
    wrong.work.checks += 1;
    assert!(wrong.verify(&p, SLICE));
    assert!(m.publish_report(stamp("run"), &p, &wrong).is_err());
    m.publish_report(stamp("run"), &p, &r)?;
    let i = m.observe(&key("run"), query(&spec.key.id))?;
    assert_eq!(
        m.receipt(i).unwrap().reading.as_ref().unwrap().value,
        r.work.checks as i64
    );
    assert_eq!(m.remaining(), (2, 8 * SLICE));
    Ok(())
}

#[cfg(feature = "harness")]
#[test]
fn harness_only_projects_the_host_snapshot() {
    use this_harness::{ToolCall, Toolbox};
    let m = rig(1);
    let port = MonitorTool(&m);
    let call = |arguments| {
        futures::executor::block_on(port.call(&ToolCall {
            id: "1".into(),
            name: port.specs()[0].name.clone(),
            arguments,
        }))
    };
    assert_eq!(call(json!({})).structured, Some(m.view()));
    assert!(call(json!({"grant":true})).refused.is_some());
    assert_eq!(m.remaining(), (1, 12 * SLICE));
}

#[test]
fn independent_references_must_also_agree_with_each_other() -> Result<(), String> {
    let mut m = rig(4);
    let mut wide = spec("uncertain");
    wide.uncertainty = 1;
    m.register_typed(wide, Capability::Allowed, |input: i64, _, _| Ok(input))?;
    let a = m.observe(&key("a"), query("uncertain"))?;
    let b = m.observe(&key("a"), query("uncertain"))?;
    assert!(m.challenge(a, reference(&m, a, 1))?);
    assert_eq!(m.decision(a), Decision::Pass);
    let mut conflict = reference(&m, b, 3);
    conflict.source = key("second");
    assert!(!m.challenge(b, conflict)?);
    for id in [a, b] {
        assert_eq!(m.status(id), Status::Invalidated);
        assert_eq!(m.decision(id), Decision::Hold);
    }
    m.publish(stamp("malformed"), "mm/v1".into(), json!("2"))?;
    let refused = m.observe(&key("malformed"), query("uncertain"))?;
    assert_eq!(m.status(refused), Status::Refused);
    assert_eq!(m.remaining().0, 1);
    Ok(())
}

#[test]
fn one_request_cannot_supply_incompatible_signatures() {
    let mut m = rig(2);
    let test = experiment("x");
    let mut other = test.clone();
    other.predictions.reverse();
    assert!(m.diagnose(&key("a"), ask(vec![test, other])).is_err());
    assert_eq!(m.remaining(), (2, 12 * SLICE));
}

fn publish_extra(m: &mut Monitor, id: &str, value: i64) -> Result<(), String> {
    m.publish(stamp(id), "mm/v1".into(), json!(value))
}

#[test]
fn series_review_consumes_exact_receipts_and_preserves_audit_order() -> Result<(), String> {
    let mut m = rig(8);
    publish_extra(&mut m, "c", 3)?;
    publish_extra(&mut m, "d", 4)?;
    publish_extra(&mut m, "alias", 2)?;
    let first = experiment("x");
    let mut no_split = first.clone();
    no_split.predictions.fill(2);
    let id = m.diagnose_series(&[key("a"), key("b")], ask(vec![no_split, first.clone()]))?;
    let selected = m.receipt(0).unwrap();
    assert_eq!(selected.origin.stamp.object, key("b"));
    assert_eq!(
        m.replay(id)?.rounds().next().unwrap().1.sample.source,
        selected.proof
    );
    assert!(m.forecast(id, &key("b"), first.clone()).is_err());
    assert!(m.forecast(id, &key("alias"), first.clone()).is_err());
    for (name, value) in [("c", 3), ("d", 4)] {
        let mut test = first.clone();
        test.predictions[2] = value;
        assert_eq!(m.forecast(id, &key(name), test)?, Some(value));
    }
    for (name, value) in [("d", 4), ("c", 3)] {
        let r = m.observe(&key(name), query("x"))?;
        assert!(m.review_receipt(id, r).is_err());
        assert!(m.challenge(r, reference(&m, r, value))?);
        let budget = m.remaining();
        assert_eq!(m.review_receipt(id, r)?, Some(true));
        assert!(m.review_receipt(id, r).is_err());
        assert_eq!(budget, m.remaining());
        assert!(m.replay(id)?.qualified(0).is_some());
        assert_eq!(m.inspect_receipt(r).unwrap()["row"], m.view()["rows"][r]);
    }
    let old = m.view();
    m.advance(&key("a"), 30)?;
    assert!(m.replay(id)?.qualified(0).is_some());
    m.advance(&key("c"), 30)?;
    assert!(m.replay(id).is_err());
    assert_eq!(m.view()["receipts"], old["receipts"]);
    assert_eq!(m.explain(id).unwrap()["qualified"], false);
    assert_eq!(m.explain(id).unwrap()["status"], "Invalidated");
    Ok(())
}

#[test]
fn counterexample_on_a_fresh_capture_retracts_the_forecast() -> Result<(), String> {
    let mut m = rig(4);
    let id = m.diagnose(&key("a"), ask(vec![experiment("x")]))?;
    publish_extra(&mut m, "new", -2)?;
    assert_eq!(m.forecast(id, &key("new"), experiment("x"))?, Some(2));
    let r = m.observe(&key("new"), query("x"))?;
    assert!(m.challenge(r, reference(&m, r, -2))?);
    assert_eq!(m.review_receipt(id, r)?, Some(false));
    assert!(m.journal(id).is_err());
    let report = m.explain(id).unwrap();
    assert_eq!(report["status"], "Contradiction");
    assert_eq!(report["remaining"], json!([]));
    assert_eq!(report["forecasts"][0]["receipt"], r);
    assert_eq!(
        report["journal"]["events"][1]["Review"]["sample"]["source"],
        m.receipt(r).unwrap().proof
    );
    Ok(())
}

#[test]
fn channel_import_never_accepts_grants_references_or_a_missing_reading() -> Result<(), String> {
    let mut m = rig(2);
    let mut v = json!({"object":"meter","version":1,"context":"origin","stream":"clock","epoch":7,
        "capture":4,"tick":17,"hz":300,"input":{"source":"local"},"readings":{"missing":4}});
    for forbidden in ["access", "goal", "oracle", "decision"] {
        v[forbidden] = json!(1);
        assert!(serde_json::from_value::<Frame>(v.clone()).is_err());
        v.as_object_mut().unwrap().remove(forbidden);
    }
    let frame = serde_json::from_value(v).unwrap();
    let meter = m.publish_frame("mm/v1".into(), frame)?;
    m.register_channel(spec("channel"), Capability::Allowed, "height".into())?;
    let refused = m.observe(&meter, query("channel"))?;
    assert_eq!(m.status(refused), Status::Refused);
    assert_eq!(m.receipt(refused).unwrap().cost, 1);
    assert_eq!(
        m.inspect_receipt(refused).unwrap()["row"]["origin"]["stamp"]["hz"],
        300
    );
    Ok(())
}
