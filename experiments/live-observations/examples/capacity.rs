//! Fresh graph per challenge. No target choice or reference enters the turn.
use serde_json::{Value, json};
use this_brain::{
    lab_turn,
    monitor::{self, IRIS, key},
};
use this_inert_generator::descent::instrument::{Capability, Monitor, Request, Stamp};
const CASES: &str = include_str!("../../meta-rhizome/peer/cases/brain.json");
fn turn(s: &Value, text: &str) -> Value {
    json!({"op":"turn","records":s["records"],"require_graph":true,
       "actual_graph":s["graph"],"allow_public_research":false,"text":text})
}
fn bound(q: &Value) -> Option<i64> {
    let c = &q["result"]["cap"];
    if q["authority"] != false
        || q["execution"] != "none"
        || c["mode"] != "cap"
        || c["currency"] != q["result"]["candidate"]["currency"]
    {
        return None;
    }
    let n = c["numerator"]
        .as_str()?
        .parse::<i64>()
        .ok()?
        .checked_mul(100)?;
    let d = c["denominator"].as_str()?.parse::<i64>().ok()?;
    (d > 0 && n >= 0 && n % d == 0).then(|| n / d)
}
fn capture(i: usize, p: usize) -> Result<Value, String> {
    let cases: Vec<Value> = serde_json::from_str(CASES).map_err(|e| e.to_string())?;
    let c = cases.get(i).ok_or("unknown context")?;
    let cents = match p {
        0..=3 => c["cuts"][p].as_i64(),
        4 => Some(100),
        5 => c["novel"].as_i64(),
        _ => None,
    }
    .ok_or("unknown probe")?;
    let amount = if cents % 100 == 0 {
        format!("{}", cents / 100)
    } else {
        format!("{},{:02}", cents / 100, cents % 100)
    };
    let question = if p == 4 {
        "Est-ce compatible avec 1 euro ?".to_string()
    } else if p == 5 {
        format!("À {amount} euros, ça passe ?")
    } else {
        format!("Est-ce compatible avec {amount} euros ?")
    };
    let init = lab_turn(&json!({"op":"inspect","records":[]}))?;
    let prior = lab_turn(&turn(&init, c["prefix"].as_str().ok_or("missing prefix")?))?;
    let object = format!("brain/run-{i}-{p}");
    let mut m = Monitor::new(vec![], 1, 1)?;
    monitor::register(&mut m, Capability::Allowed)?;
    let stamp = Stamp {
        object: key(&object),
        context: "budget v1".into(),
        stream: object.clone(),
        epoch: 1,
        capture: 1,
        tick: 1,
        hz: 1,
    };
    let obs = monitor::turn_observed(&mut m, stamp, &turn(&prior, &question))?;
    let receipt = &obs["turn_receipt"];
    if receipt["prefix"] != prior["turn_receipt"]["head"]
        || !obs["tool_request"].is_null()
        || !obs["avatar_request"].is_null()
    {
        return Err("invalid or active turn".into());
    }
    let id = m.observe(
        &key(&object),
        Request {
            instrument: key(IRIS),
            parameter: 0,
            parents: vec![],
        },
    )?;
    let r = m.receipt(id).ok_or("missing receipt")?;
    let read = r
        .reading
        .as_ref()
        .ok()
        .map(|x| x.value)
        .filter(|x| matches!(x, 0 | 1));
    let q = &obs["world"]["goal_spec_query"];
    let code = if p == 4 {
        read.and_then(|_| bound(q))
    } else {
        read
    };
    let readings = code.map_or_else(|| json!({}), |value| json!({"value":value}));
    let truth = c["cap"].as_i64().ok_or("absent annotation")?;
    let oracle = if p == 4 {
        truth
    } else {
        i64::from(truth >= cents)
    };
    Ok(
        json!({"frame":{"object":object,"stream":object,"version":1,"context":"brain/goal-graph/1","epoch":1,"capture":1,"tick":1,"hz":1,
    "input":{"act":obs["act"],"question":question,"prefix":receipt["prefix"],"head":receipt["head"],"sensor":r.proof,"constraint":q["result"]["constraint_digest"]},"readings":readings},"oracle":oracle}),
    )
}
fn main() -> Result<(), String> {
    let args = std::env::args()
        .skip(1)
        .map(|a| a.parse::<usize>().map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    match args.as_slice() {
        [] => {
            for i in 0..18 {
                for j in 0..6 {
                    println!("{}", capture(i, j)?);
                }
            }
        }
        [i, p] => println!("{}", capture(*i, *p)?),
        _ => return Err("expected [case probe]".into()),
    }
    Ok(())
}

#[test]
fn exact_amount_or_refusal() -> Result<(), String> {
    let mut q = json!({"execution":"none","authority":false,"result":{"candidate":{"currency":"eur"},"cap":{"mode":"cap","currency":"eur","numerator":"33","denominator":"2"}}});
    assert_eq!(bound(&q), Some(1650));
    q["result"]["cap"]["denominator"] = json!("7");
    assert_eq!(bound(&q), None);
    q["result"]["cap"]["denominator"] = json!("0");
    assert_eq!(bound(&q), None);
    for p in [0, 4, 5] {
        let x = capture(7, p)?;
        assert_eq!(x["frame"]["readings"]["value"], x["oracle"]);
    }
    Ok(())
}
