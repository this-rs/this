//! Fresh graph per challenge. No target choice or reference enters the turn.
use serde_json::{Value, json};
use this_brain::{
    lab_turn,
    monitor::{self, IRIS, key},
};
use this_inert_generator::descent::instrument::{Capability, Monitor, Request, Stamp};
const CASES: &str = include_str!("../../meta-rhizome/peer/cases/brain.json");
const HOLDOUT: &str = include_str!("../../meta-rhizome/allocation/cases/brain.json");
const FRESH: &str = include_str!("../../meta-rhizome/allocation/fresh/cases/brain.json");

/// Evidence for a *single* immutable initial turn. Neither the probe nor
/// the case annotations are arguments. A later turn needs its own proof.
#[derive(serde::Serialize)]
struct Gate<'a> {
    version: &'static str,
    prefix: &'a str,
    numeric: usize,
}

fn gate(prior: &Value) -> Result<Gate<'_>, String> {
    let receipt = &prior["turn_receipt"];
    let prefix = receipt["head"].as_str().ok_or("missing prior head")?;
    let (episode, history) = prior["records"]
        .as_array()
        .and_then(|records| records.split_last())
        .ok_or("missing prior episode")?;
    if receipt["schema"] != "this-turn/1"
        || receipt["prefix"] != ""
        || receipt["projection_checked"] != true
        || episode["digest"] != prefix
        || episode["body"]["kind"] != "episode"
        || episode["body"]["act"] != prior["act"]
        || history.iter().any(|r| {
            r["body"]["kind"] != "directive"
                && !(prior["act"] == "clarify" && r["body"]["kind"] == "open_question")
        })
    {
        return Err("unverified initial goal state".into());
    }
    // In a fresh episode, every admitted constraint has one directive.
    // Reject unrecognised representations instead of treating them as empty.
    let records = history
        .iter()
        .map(|r| &r["body"]["directive"])
        .filter(|d| d["kind"] == "constraint")
        .collect::<Vec<_>>();
    let specs = if prior["act"] == "composite_goal" {
        prior["world"]["goal_graph"]["constraints"]
            .as_array()
            .ok_or("missing goal constraints")?
            .as_slice()
    } else if matches!(
        prior["act"].as_str(),
        Some("project_plan" | "clarify" | "composite_goal_repair")
    ) {
        &[]
    } else {
        return Err("unsupported initial act".into());
    };
    if specs.len() != records.len()
        || specs.iter().zip(records).any(|(s, d)| {
            !s["source"].is_string() || s["source"] != d["source"] || !s["kind"].is_string()
        })
    {
        return Err("unbound prior constraints".into());
    }
    let numeric = specs
        .iter()
        .filter(|s| s["kind"] == "budget" && s["numeric"].is_object())
        .count();
    if numeric > 1 {
        return Err("multiple numeric budgets outside the cohort".into());
    }
    Ok(Gate {
        version: "brain/prior-budget/1",
        prefix,
        numeric,
    })
}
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
    probe(CASES, "run", i, p)
}
fn holdout(i: usize, p: usize) -> Result<Value, String> {
    probe(HOLDOUT, "holdout", i, p)
}
fn fresh(i: usize, p: usize) -> Result<Value, String> {
    probe(FRESH, "fresh", i, p)
}
fn probe(data: &str, cohort: &str, i: usize, p: usize) -> Result<Value, String> {
    let cases: Vec<Value> = serde_json::from_str(data).map_err(|e| e.to_string())?;
    let c = cases.get(i).ok_or("unknown context")?;
    let init = lab_turn(&json!({"op":"inspect","records":[]}))?;
    let prior = lab_turn(&turn(&init, c["prefix"].as_str().ok_or("missing prefix")?))?;
    let proof = (cohort == "fresh").then(|| gate(&prior)).transpose()?;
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
    let object = format!("brain/{cohort}-{i}-{p}");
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
    let code = if proof.as_ref().is_some_and(|g| g.numeric == 0) {
        // All thresholds, the scalar audit and the novel request require
        // this same premise. A contrary native answer breaks the contract.
        if read.is_some() || !q["result"]["cap"].is_null() {
            return Err("numeric answer without a prior budget".into());
        }
        None
    } else if p == 4 {
        read.and_then(|_| bound(q))
    } else {
        read
    };
    let readings = code.map_or_else(|| json!({}), |value| json!({"value":value}));
    let oracle = match c["cap"].as_i64() {
        Some(truth) if p == 4 => truth,
        Some(truth) => i64::from(truth >= cents),
        // The historical wire requires an integer. This placeholder is
        // unreachable by the scorer, which challenges only present readings.
        None if c["cap"].is_null() && proof.as_ref().is_some_and(|g| g.numeric == 0) => 0,
        None => return Err("absent annotation for measurable budget".into()),
    };
    let mut input = json!({"act":obs["act"],"question":question,"prefix":receipt["prefix"],
        "head":receipt["head"],"sensor":r.proof,"constraint":q["result"]["constraint_digest"]});
    if let Some(proof) = proof {
        input["gate"] = json!(proof);
    }
    Ok(
        json!({"frame":{"object":object,"stream":object,"version":1,"context":"brain/goal-graph/1",
        "epoch":1,"capture":1,"tick":1,"hz":1,"input":input,"readings":readings},"oracle":oracle}),
    )
}
fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1).peekable();
    type Probe = fn(usize, usize) -> Result<Value, String>;
    let (read, count): (Probe, _) = if args.next_if(|s| s == "--holdout").is_some() {
        (holdout, 24)
    } else if args.next_if(|s| s == "--fresh").is_some() {
        (fresh, 24)
    } else {
        (capture, 18)
    };
    let args = args
        .map(|a| a.parse::<usize>().map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    match args.as_slice() {
        [] => {
            for i in 0..count {
                for j in 0..6 {
                    println!("{}", read(i, j)?);
                }
            }
        }
        [i, p] => println!("{}", read(*i, *p)?),
        _ => return Err("expected [--holdout|--fresh] [case probe]".into()),
    }
    Ok(())
}

#[test]
fn disjoint_addresses_and_bounds() -> Result<(), String> {
    let old = capture(0, 0)?;
    let new = holdout(0, 0)?;
    let last = holdout(23, 5)?;
    for field in ["object", "stream"] {
        assert_eq!(old["frame"][field], "brain/run-0-0");
        assert_eq!(new["frame"][field], "brain/holdout-0-0");
        assert_eq!(last["frame"][field], "brain/holdout-23-5");
    }
    assert!(capture(18, 0).is_err());
    assert!(holdout(24, 0).is_err());
    assert!(holdout(0, 6).is_err());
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

#[test]
fn fresh_proof_is_about_the_admitted_state() -> Result<(), String> {
    let cases: Vec<Value> = serde_json::from_str(FRESH).map_err(|e| e.to_string())?;
    // Numeric, omitted, numeric in an unadmitted utterance, qualitative.
    for i in [0, 1, 2, 4] {
        let first = fresh(i, 0)?;
        let prior = &first["frame"]["input"]["gate"];
        assert_eq!(prior["version"], "brain/prior-budget/1");
        assert_eq!(prior["numeric"], usize::from(i == 0));
        for p in 0..6 {
            let packet = fresh(i, p)?;
            let frame = &packet["frame"];
            let name = format!("brain/fresh-{i}-{p}");
            assert_eq!(frame["object"], name);
            assert_eq!(frame["stream"], name);
            assert_eq!(frame["input"]["prefix"], prior["prefix"]);
            assert_eq!(&frame["input"]["gate"], prior);
            if i == 0 {
                assert_eq!(frame["readings"]["value"], packet["oracle"]);
            } else {
                assert_eq!(frame["readings"], json!({}));
                assert!(frame["input"]["constraint"].is_null());
            }
        }
        // A different annotation must change only the external reference.
        let mut changed = cases.clone();
        changed[i]["cap"] = json!(76543);
        let annotated = probe(&json!(changed).to_string(), "fresh", i, 4)?;
        let original = fresh(i, 4)?;
        assert_ne!(annotated["oracle"], original["oracle"]);
        assert_eq!(annotated["frame"], original["frame"]);
        // A new threshold cannot repair the prior.
        changed[i]["novel"] = json!(99999);
        let x = probe(&json!(changed).to_string(), "fresh", i, 5)?;
        assert_eq!(&x["frame"]["input"]["gate"], prior);
        assert_eq!(x["frame"]["readings"] == json!({}), i != 0);
    }
    assert!(fresh(24, 0).is_err());
    assert!(fresh(0, 6).is_err());
    Ok(())
}

#[test]
fn fresh_proof_rejects_unbound_or_revised_state() -> Result<(), String> {
    let init = lab_turn(&json!({"op":"inspect","records":[]}))?;
    let prior = lab_turn(&turn(
        &init,
        "Je veux préparer un meuble, budget maximum 70 euros.",
    ))?;
    assert_eq!(gate(&prior)?.numeric, 1);
    let mut broken = prior.clone();
    broken["turn_receipt"]["head"] = json!("foreign");
    assert!(gate(&broken).is_err());
    broken = prior.clone();
    broken["world"]["goal_graph"]["constraints"] = json!([]);
    assert!(gate(&broken).is_err());
    broken = prior.clone();
    broken["turn_receipt"]["projection_checked"] = json!(false);
    assert!(gate(&broken).is_err());
    let next = lab_turn(&turn(&prior, "Est-ce compatible avec 10 euros ?"))?;
    assert!(gate(&next).is_err());
    Ok(())
}
