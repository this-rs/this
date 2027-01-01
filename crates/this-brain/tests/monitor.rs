#![cfg(feature = "monitor")]
use serde_json::json;
use this_brain::{descent::instrument::*, monitor::*};

fn stamp() -> Stamp {
    Stamp {
        object: key("turn"),
        stream: "dialogue".into(),
        context: "test".into(),
        epoch: 1,
        capture: 1,
        tick: 7,
        hz: 50,
    }
}
fn read(m: &mut Monitor) -> Result<usize, String> {
    m.observe(
        &key("turn"),
        Request {
            instrument: key(BRAIN),
            parameter: 0,
            parents: vec![],
        },
    )
}

#[test]
fn unknown_semantics_does_not_confirm_a_proposal() -> Result<(), String> {
    let mut m = Monitor::new(vec![], 1, 1)?;
    register(&mut m, Capability::Allowed)?;
    let input = json!({"theory":{"known":[],"why":["approved"]},"forms":[{"literal":"approved","text":"Oui"}]});
    let answer = compose_observed(&mut m, stamp(), &input)?;
    assert_eq!(answer, this_brain::compose_semantics(&input)?);
    let id = read(&mut m)?;
    assert_eq!(m.receipt(id).unwrap().reading.as_ref().unwrap().value, 2);
    assert_eq!(m.decision(id), Decision::Hold);
    Ok(())
}

#[cfg(feature = "lab-dialogue")]
#[test]
fn iris_reads_the_live_owner_and_cannot_reopen_an_expired_result() -> Result<(), String> {
    let mut m = Monitor::new(vec![], 1, 1)?;
    register(&mut m, Capability::Allowed)?;
    let init = this_brain::lab_turn(&json!({"op":"inspect","records":[]}))?;
    assert!(turn_observed(&mut m, stamp(), &json!({"op":"turn","text":"Salut"})).is_err());
    compose_observed(
        &mut m,
        stamp(),
        &json!({"theory":{"known":["ok"],"why":["ok"]},"forms":[{"literal":"ok","text":"Oui"}]}),
    )?;
    let i = read(&mut m)?;
    let graph = &init["graph"];
    let records = &init["records"];
    assert!(iris_inspect(&m, i, records, &json!({})).is_err());
    assert!(iris_inspect(&m, 44, records, graph).is_err());
    let a = iris_inspect(&m, i, records, graph)?;
    assert_eq!(a["self"]["name"], "Iris");
    assert_eq!(a["world"]["row"]["value"], 1);
    m.advance(&key("turn"), 8)?;
    let b = iris_inspect(&m, i, records, graph)?;
    assert_eq!(a["world"]["receipt"], b["world"]["receipt"]);
    assert_eq!(b["world"]["row"]["status"], "Invalidated");
    assert!(b["text"].as_str().unwrap().contains("invalidé"));
    assert_eq!(a["records"], b["records"]);
    assert_eq!(m.remaining(), (0, 1));
    Ok(())
}

#[cfg(feature = "lab-dialogue")]
#[test]
fn reference_requires_a_real_project_ambiguity() -> Result<(), String> {
    let mut m = Monitor::new(vec![], 12, 1)?;
    register(&mut m, Capability::Allowed)?;
    register_reference(&mut m, Capability::Allowed)?;
    let init = this_brain::lab_turn(&json!({"op":"inspect","records":[]}))?;
    let first = |text: &str| {
        this_brain::lab_turn(
            &json!({"op":"turn","records":[],"text":text,"actual_graph":init["graph"],"require_graph":true}),
        )
    };
    let pair = first(
        "Je veux installer un bassin, budget maximum 82 euros. Je veux décorer un paravent, budget maximum 31 euros.",
    )?;
    let other =
        first("Je prépare un atelier pour huit personnes avec un budget maximum de 96 euros.")?;
    for (n, (prefix, text, reference, budget)) in [
        (&pair, "Est-ce compatible avec 39 euros ?", Some(1), Some(2)),
        (&pair, "Et avec 39 euros ?", Some(1), None),
        (
            &pair,
            "Pour le premier objectif, est-ce compatible avec 39 euros ?",
            Some(0),
            Some(1),
        ),
        (&other, "Finalement, 12.", None, None),
    ]
    .into_iter()
    .enumerate()
    {
        let mut t = stamp();
        t.capture = n as u64 + 1;
        t.object.version = t.capture;
        let object = t.object.clone();
        let out = turn_observed(
            &mut m,
            t,
            &json!({"op":"turn","records":prefix["records"],"text":text,
            "require_graph":true,"actual_graph":prefix["graph"],"allow_public_research":false}),
        )?;
        for (sensor, expected) in [(REFERENCE, reference), (IRIS, budget)] {
            let id = m.observe(
                &object,
                Request {
                    instrument: key(sensor),
                    parameter: 0,
                    parents: vec![],
                },
            )?;
            let r = m.receipt(id).unwrap();
            assert_eq!(
                r.reading.as_ref().ok().map(|v| v.value),
                expected,
                "{sensor} {text} {} {} {:?}",
                out["act"],
                out["world"],
                prefix["records"]
            );
            assert_eq!(m.verify(id, 1), expected.is_some());
        }
    }
    let mut fresh = stamp();
    fresh.capture = 5;
    fresh.object.version = 5;
    assert!(turn_observed(&mut m,fresh,&json!({"op":"turn","records":pair["records"],"actual_graph":{},"text":"Et avec 39 euros ?","require_graph":true})).is_err());
    Ok(())
}
