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
