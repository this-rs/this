use serde::Deserialize;
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::Read;
use std::path::Path;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
struct Strict(Value);
impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Json;
        impl<'de> Visitor<'de> for Json {
            type Value = Strict;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("JSON without duplicate keys")
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::Bool(v)))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::from(v)))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::from(v)))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<Strict, E> {
                Number::from_f64(v)
                    .map(|n| Strict(Value::Number(n)))
                    .ok_or_else(|| E::custom("nonfinite number"))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::String(v.into())))
            }
            fn visit_none<E: de::Error>(self) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_unit<E: de::Error>(self) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut a: A,
            ) -> std::result::Result<Strict, A::Error> {
                let mut out = Vec::new();
                while let Some(Strict(v)) = a.next_element()? {
                    out.push(v);
                }
                Ok(Strict(Value::Array(out)))
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut a: A,
            ) -> std::result::Result<Strict, A::Error> {
                let mut out = Map::new();
                while let Some((k, Strict(v))) = a.next_entry::<String, Strict>()? {
                    if out.insert(k.clone(), v).is_some() {
                        return Err(de::Error::custom(format!("duplicate key {k}")));
                    }
                }
                Ok(Strict(Value::Object(out)))
            }
        }
        d.deserialize_any(Json)
    }
}
fn decode(bytes: &[u8]) -> Result<Value> {
    Ok(serde_json::from_slice::<Strict>(bytes)?.0)
}

const AXES: [&str; 3] = ["brain", "3d", "game"];
const ARMS: [&str; 3] = ["local", "allocation", "learned"];
const SCENARIOS: [&str; 3] = ["available", "permanent", "transient"];
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Case {
    scenario: usize,
    rotation: usize,
    reverse: bool,
    classes: [Option<usize>; 3],
}
type DecisionKey = (usize, usize, bool, usize, Vec<(String, Option<usize>)>);
type Decisions = BTreeMap<DecisionKey, String>;
type Rows = BTreeMap<Case, Value>;
type OrderKey = (usize, usize, bool, usize);
fn req(ok: bool, msg: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(msg.to_owned().into())
    }
}
fn obj(v: &Value) -> Result<&Map<String, Value>> {
    v.as_object().ok_or("expected object".into())
}
fn arr(v: &Value) -> Result<&Vec<Value>> {
    v.as_array().ok_or("expected array".into())
}
fn field<'a>(v: &'a Value, k: &str) -> Result<&'a Value> {
    v.get(k).ok_or_else(|| format!("missing field {k}").into())
}
fn strval(v: &Value) -> Result<&str> {
    v.as_str().ok_or("expected string".into())
}
fn num(v: &Value) -> Result<usize> {
    Ok(usize::try_from(
        v.as_u64().ok_or("expected nonnegative integer")?,
    )?)
}
fn boolean(v: &Value) -> Result<bool> {
    v.as_bool().ok_or("expected bool".into())
}
fn optnum(v: &Value) -> Result<Option<usize>> {
    if v.is_null() {
        Ok(None)
    } else {
        Ok(Some(num(v)?))
    }
}
fn exact(v: &Value, keys: &[&str]) -> Result<()> {
    let m = obj(v)?;
    req(
        m.len() == keys.len() && keys.iter().all(|k| m.contains_key(*k)),
        "unexpected row/run structure",
    )
}
fn index(names: &[&str], v: &Value) -> Result<usize> {
    let v = strval(v)?;
    names
        .iter()
        .position(|x| *x == v)
        .ok_or("unrecognized axis/arm/scenario".into())
}
fn digest(raw: &[u8]) -> String {
    Sha256::digest(raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn jsonl(raw: &[u8]) -> Result<Vec<Value>> {
    std::str::from_utf8(raw)?
        .lines()
        .map(|l| decode(l.as_bytes()))
        .collect()
}
fn read(path: &Path) -> Result<Vec<u8>> {
    Ok(std::fs::read(path)?)
}
fn universe() -> Vec<Case> {
    let mut out = Vec::new();
    for scenario in 0..3 {
        for rotation in 0..3 {
            for reverse in [false, true] {
                let brain: Vec<_> = if scenario == 1 {
                    vec![None]
                } else {
                    (0..5).map(Some).collect()
                };
                for b in brain {
                    for x in 0..5 {
                        for y in 0..5 {
                            out.push(Case {
                                scenario,
                                rotation,
                                reverse,
                                classes: [b, Some(x), Some(y)],
                            })
                        }
                    }
                }
            }
        }
    }
    out
}
fn case_key(row: &Value) -> Result<Case> {
    exact(
        row,
        &[
            "scenario",
            "rotation",
            "reverse",
            "classes",
            "local",
            "allocation",
            "learned",
        ],
    )?;
    let cs = arr(field(row, "classes")?)?;
    req(cs.len() == 3, "invalid classes length")?;
    Ok(Case {
        scenario: index(&SCENARIOS, field(row, "scenario")?)?,
        rotation: num(field(row, "rotation")?)?,
        reverse: boolean(field(row, "reverse")?)?,
        classes: [optnum(&cs[0])?, optnum(&cs[1])?, optnum(&cs[2])?],
    })
}
fn probe(p: &str) -> Result<(usize, usize)> {
    let (a, b) = p.split_once('/').ok_or("invalid probe")?;
    let i = AXES
        .iter()
        .position(|x| *x == a)
        .ok_or("invalid probe axis")?;
    let k = b.parse::<usize>()?;
    req(k < 4 && b == k.to_string(), "invalid probe cut")?;
    Ok((i, k))
}
fn check_run(run: &Value, arm: usize, case: &Case, decisions: &mut Decisions) -> Result<()> {
    check_run_budget(run, arm, case, decisions, 6, false).map(|_| ())
}
fn check_run_budget(
    run: &Value,
    arm: usize,
    case: &Case,
    decisions: &mut Decisions,
    budget: usize,
    lowercase: bool,
) -> Result<[Vec<usize>; 3]> {
    exact(
        run,
        &["plan", "answers", "live", "journal", "steps", "checks"],
    )?;
    let hash = strval(field(run, "journal")?)?;
    req(
        hash.len() == 64
            && hash
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && (!lowercase || !b.is_ascii_uppercase())),
        "invalid digest",
    )?;
    num(field(run, "steps")?)?;
    num(field(run, "checks")?)?;
    let plan = arr(field(run, "plan")?)?;
    let answers = arr(field(run, "answers")?)?;
    req(
        plan.len() == budget && answers.len() == budget,
        "invalid probe count",
    )?;
    let mut seen = BTreeSet::new();
    let mut live = [
        vec![0, 1, 2, 3, 4],
        vec![0, 1, 2, 3, 4],
        vec![0, 1, 2, 3, 4],
    ];
    let mut prefix = Vec::new();
    let mut first_brain = true;
    for (p, a) in plan.iter().zip(answers) {
        let p = strval(p)?;
        req(seen.insert(p), "repeated probe")?;
        let (i, cut) = probe(p)?;
        let k = (arm, case.rotation, case.reverse, budget, prefix.clone());
        if let Some(previous) = decisions.get(&k) {
            req(previous == p, "anticipation")?
        } else {
            decisions.insert(k, p.to_owned());
        }
        let refusal = i == 0 && (case.scenario == 1 || (case.scenario == 2 && first_brain));
        let a = optnum(a)?;
        if refusal {
            req(a.is_none(), "expected refusal")?
        } else {
            let class = case.classes[i].ok_or("missing class")?;
            let expected = usize::from(class > cut);
            req(a == Some(expected), "wrong answer")?;
            live[i].retain(|c| usize::from(*c > cut) == expected);
        }
        if i == 0 {
            first_brain = false
        }
        prefix.push((p.to_owned(), a));
    }
    req(field(run, "live")? == &json!(live), "wrong live sets")?;
    Ok(live)
}
fn rows(raw: &[u8]) -> Result<Rows> {
    let expected: BTreeSet<_> = universe().into_iter().collect();
    let mut out = Rows::new();
    let mut decisions = Decisions::new();
    for (i, row) in jsonl(raw)?.into_iter().enumerate() {
        let res: Result<()> = (|| {
            let case = case_key(&row)?;
            req(
                expected.contains(&case) && !out.contains_key(&case),
                "unexpected or duplicate case",
            )?;
            for (a, arm) in ARMS.iter().enumerate() {
                check_run(field(&row, arm)?, a, &case, &mut decisions)?;
            }
            if case.scenario == 0 {
                req(
                    row["local"]["plan"] == row["allocation"]["plan"]
                        && row["local"]["plan"] == row["learned"]["plan"],
                    "different plans without refusals",
                )?;
            }
            out.insert(case, row);
            Ok(())
        })();
        if let Err(e) = res {
            return Err(format!("line {}: {e}", i + 1).into());
        }
    }
    req(
        out.len() == expected.len(),
        &format!("missing {} cases", expected.len() - out.len()),
    )?;
    Ok(out)
}
fn counts() -> Value {
    json!({"brain":0,"3d":0,"game":0})
}
fn blank() -> Value {
    json!({"plans":0,"singletons":{"local":counts(),"allocation":counts(),"learned":counts()},"learned_vs":{"local":{"wins":counts(),"losses":counts(),"plans_with_losses":0,"first_loss":{}},"allocation":{"wins":counts(),"losses":counts(),"plans_with_losses":0,"first_loss":{}}}})
}
fn inc(v: &mut Value) {
    *v = json!(v.as_u64().unwrap() + 1)
}
fn finite_summary(raw: &[u8]) -> Result<Value> {
    let rows = rows(raw)?;
    let mut results = [blank(), blank(), blank()];
    for case in universe() {
        let row = &rows[&case];
        let out = &mut results[case.scenario];
        inc(&mut out["plans"]);
        let mut solved = [[false; 3]; 3];
        for (a, arm) in ARMS.iter().enumerate() {
            for (i, d) in AXES.iter().enumerate() {
                solved[a][i] = row[*arm]["live"][i].as_array().unwrap().len() == 1;
                if solved[a][i] {
                    inc(&mut out["singletons"][*arm][*d]);
                }
            }
        }
        for (a, arm) in ARMS[..2].iter().enumerate() {
            let pair = &mut out["learned_vs"][*arm];
            let mut loss = false;
            for (i, d) in AXES.iter().enumerate() {
                if solved[2][i] && !solved[a][i] {
                    inc(&mut pair["wins"][*d]);
                }
                if solved[a][i] && !solved[2][i] {
                    loss = true;
                    inc(&mut pair["losses"][*d]);
                    if pair["first_loss"].get(*d).is_none() {
                        let mut wit = json!({"rotation":row["rotation"],"reverse":row["reverse"],"classes":row["classes"],"learned":row["learned"]["plan"],"remaining":row["learned"]["live"][i]});
                        wit[*arm] = row[*arm]["plan"].clone();
                        pair["first_loss"][*d] = wit;
                    }
                }
            }
            if loss {
                inc(&mut pair["plans_with_losses"]);
            }
        }
    }
    Ok(
        json!({"sha256":digest(raw),"rows":rows.len(),"scenarios":{"available":results[0],"permanent":results[1],"transient":results[2]}}),
    )
}
fn record(row: &Value) -> Result<OrderKey> {
    Ok((
        num(field(row, "case")?)?,
        num(field(row, "rotation")?)?,
        boolean(field(row, "reverse")?)?,
        index(&ARMS, field(row, "arm")?)?,
    ))
}
fn journal(k: OrderKey) -> Result<String> {
    let (i, r, rev, a) = k;
    req(r < 3 && i < 24, "order out of domain")?;
    let mut order = [AXES[r], AXES[(r + 1) % 3], AXES[(r + 2) % 3]];
    if rev {
        order.reverse()
    }
    Ok(format!(
        "{}-{}-{}-{}.json",
        ARMS[a],
        i,
        usize::from(rev),
        order.join("-")
    ))
}
fn compare(
    root: &Path,
    original: &Path,
    connected: bool,
) -> Result<(BTreeMap<OrderKey, Value>, String)> {
    let mut old = BTreeMap::new();
    for row in jsonl(&read(original)?)? {
        let key = (
            num(field(&row, "case")?)?,
            boolean(field(&row, "reverse")?)?,
            strval(field(&row, "arm")?)?.to_owned(),
        );
        req(old.insert(key, row).is_none(), "duplicate original case")?;
    }
    let model = rows(&read(&root.join("boundary.jsonl"))?)?;
    let folder = root.join("orders");
    let raw = read(&folder.join("runs.jsonl"))?;
    let mut runs = BTreeMap::new();
    for row in jsonl(&raw)? {
        let k = record(&row)?;
        let (i, r, rev, a) = k;
        req(!runs.contains_key(&k), "duplicate order")?;
        let past = old
            .get(&(i, rev, ARMS[a].to_owned()))
            .ok_or("missing primary reference")?;
        if i % 3 == r {
            let mut reference = past.clone();
            reference["rotation"] = json!(r);
            req(row == reference, "changed primary result")?;
        }
        req(
            digest(&read(&folder.join(journal(k)?))?) == strval(field(&row, "journal")?)?,
            "wrong journal",
        )?;
        req(
            field(&row, "spent")? == &json!(12) && field(&row, "remaining")? == &json!([0, 0]),
            "budget",
        )?;
        let results = obj(field(&row, "outcomes")?)?;
        req(results.len() == 3, "outcome domains")?;
        let mut classes = [None; 3];
        for (i, d) in AXES.iter().enumerate() {
            classes[i] = optnum(field(field(field(&row, "outcomes")?, d)?, "truth")?)?;
        }
        let c = Case {
            scenario: usize::from(classes[0].is_none()),
            rotation: r,
            reverse: rev,
            classes,
        };
        let finite = &model.get(&c).ok_or("missing finite model")?[ARMS[a]];
        req(
            field(&row, "plan")? == field(finite, "plan")?,
            "finite plan mismatch",
        )?;
        for (i, d) in AXES.iter().enumerate() {
            let o = field(field(&row, "outcomes")?, d)?;
            let p = field(field(past, "outcomes")?, d)?;
            req(
                field(o, "live")? == &arr(field(finite, "live")?)?[i],
                "finite projection mismatch",
            )?;
            for f in ["truth", "observed", "verification"] {
                req(field(o, f)? == field(p, f)?, "changed audit")?;
            }
            req(
                boolean(field(o, "qualified")?)?
                    == (field(o, "live")? == &json!([field(o, "truth")?])),
                "qualification",
            )?;
            let forecast = field(o, "forecast")?;
            req(
                forecast.is_null() || forecast == field(o, "observed")?,
                "incorrect forecast",
            )?;
        }
        runs.insert(k, row);
    }
    let expected: BTreeSet<_> = (0..24)
        .flat_map(|i| {
            (0..3).flat_map(move |r| {
                [false, true]
                    .into_iter()
                    .flat_map(move |v| (0..3).map(move |a| (i, r, v, a)))
            })
        })
        .collect();
    req(
        runs.keys().copied().collect::<BTreeSet<_>>() == expected,
        "incomplete order matrix",
    )?;
    if connected {
        let live = root.join("witness");
        let mut requested = Vec::new();
        for (i, r) in [(6, 0), (15, 0), (15, 1)] {
            for a in 0..3 {
                let k = (i, r, false, a);
                requested.push(runs[&k].clone());
                let name = journal(k)?;
                req(
                    read(&live.join(&name))? == read(&folder.join(&name))?,
                    "different live proof",
                )?;
            }
        }
        req(
            jsonl(&read(&live.join("runs.jsonl"))?)? == requested,
            "different live decisions",
        )?;
    }
    Ok((runs, digest(&raw)))
}
fn report(runs: &BTreeMap<OrderKey, Value>, primary: bool) -> Result<Value> {
    let orders: Vec<_> = (0..24)
        .flat_map(|i| (0..3).flat_map(move |r| [false, true].into_iter().map(move |v| (i, r, v))))
        .filter(|(i, r, _)| (i % 3 == *r) == primary)
        .collect();
    let mut out =
        json!({"plans_per_arm":orders.len(),"purchases_and_audits_per_arm":12*orders.len()});
    for criterion in ["class", "novel"] {
        let mut yes: [BTreeSet<(&str, usize, usize, bool)>; 3] =
            std::array::from_fn(|_| BTreeSet::new());
        for (i, r, v) in orders.iter().copied() {
            for (a, set) in yes.iter_mut().enumerate() {
                for d in AXES {
                    let o = &runs[&(i, r, v, a)]["outcomes"][d];
                    let pass = if criterion == "class" {
                        boolean(field(o, "qualified")?)?
                    } else {
                        !field(o, "forecast")?.is_null()
                    };
                    if pass {
                        set.insert((d, i, r, v));
                    }
                }
            }
        }
        let mut successes = json!({});
        let mut paired = json!({});
        for (a, arm) in ARMS.iter().enumerate() {
            for d in AXES {
                successes[*arm][d] = json!(yes[a].iter().filter(|x| x.0 == d).count());
            }
        }
        for (a, arm) in ARMS[..2].iter().enumerate() {
            paired[*arm] = json!({"wins":yes[2].difference(&yes[a]).collect::<Vec<_>>(),"losses":yes[a].difference(&yes[2]).collect::<Vec<_>>()});
        }
        out[criterion] = json!({"successes":successes,"learned_vs":paired});
    }
    Ok(out)
}
mod fresh_finite;
mod interval_bounds;
mod producer;
mod viability;
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if (args.len() == 2 || (args.len() == 3 && args[2] == "--dual")) && args[0] == "fresh-finite" {
        let dual = args.len() == 3;
        let p = Path::new(&args[1]);
        let raw = read(&if p.is_dir() {
            p.join(if dual {
                "dual.jsonl"
            } else {
                "conditional.jsonl"
            })
        } else {
            p.to_path_buf()
        })?;
        println!(
            "{}",
            serde_json::to_string_pretty(&fresh_finite::verify(&raw, dual)?)?
        );
        return Ok(());
    }
    if args.len() == 2 && args[0] == "viability-mutations" {
        let root = Path::new(&args[1]);
        let raw = read(&root.join("protected.jsonl"))?;
        let first = raw
            .split(|b| *b == b'\n')
            .next()
            .ok_or("missing first protected row")?;
        viability::paid_prefix_mutations(&decode(first)?)?;
        producer::guarded_mutations(&decode(&read(
            &root.join("reserved/safe6-15-0-3d-game-brain.json"),
        )?)?)?;
        println!("Paid prefix and hard-exclusion mutations refused.");
        return Ok(());
    }
    if (args.len() == 3 || (args.len() == 4 && args[3] == "--live"))
        && args[0] == "viability-producers"
    {
        let result = producer::verify(Path::new(&args[1]), Path::new(&args[2]), args.len() == 4)?;
        println!("{}", serde_json::to_string_pretty(&result)?);
        return Ok(());
    }
    if args.len() == 2 && args[0] == "viability-cross" {
        interval_bounds::check(Path::new(&args[1]))?;
        println!("All 30 bounds attained. Producer and finite plans agree. Case 15 verified.");
        return Ok(());
    }
    if args.len() == 2 && args[0] == "viability-bounds-json" {
        println!(
            "{}",
            serde_json::to_string_pretty(&interval_bounds::check(Path::new(&args[1]))?)?
        );
        return Ok(());
    }
    if args.len() == 2 && args[0] == "viability-finite" {
        let root = Path::new(&args[1]);
        println!(
            "{}",
            serde_json::to_string_pretty(&viability::verify(
                &read(&root.join("boundary.jsonl"))?,
                &read(&root.join("protected.jsonl"))?
            )?)?
        );
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--metadata-target" {
        let mut bytes = Vec::new();
        std::io::stdin().read_to_end(&mut bytes)?;
        println!("{}", strval(field(&decode(&bytes)?, "target_directory")?)?);
        return Ok(());
    }
    let v = if args.len() == 2 && args[0] == "finite" {
        finite_summary(&read(Path::new(&args[1]))?)?
    } else if (args.len() == 3 || (args.len() == 4 && args[3] == "--connected"))
        && args[0] == "orders"
    {
        let (r, d) = compare(Path::new(&args[1]), Path::new(&args[2]), args.len() == 4)?;
        json!({"sha256":d,"primary":report(&r,true)?,"additional":report(&r,false)?})
    } else {
        return Err(
            "usage: this-boundary-audit finite <traces> | orders <output> <original> [--connected]"
                .into(),
        );
    };
    println!("{}", serde_json::to_string_pretty(&v)?);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> (Case, Value) {
        (
            Case {
                scenario: 2,
                rotation: 0,
                reverse: false,
                classes: [Some(0), Some(0), Some(2)],
            },
            json!({"plan":["brain/1","game/2","3d/1","3d/0","game/1","brain/2"],"answers":[null,0,0,0,1,0],"live":[[0,1,2],[0],[2]],"journal":"a".repeat(64),"steps":1,"checks":1}),
        )
    }
    #[test]
    fn paid_refusal() {
        let (c, v) = sample();
        check_run(&v, 2, &c, &mut Decisions::new()).unwrap();
        for (k, x) in [
            ("live", json!([[0], [0], [2]])),
            ("answers", json!([0, 0, 0, 0, 1, 0])),
            ("plan", json!(vec!["brain/1"; 6])),
            ("answers", json!([null, false, 0, 0, 1, 0])),
        ] {
            let mut v = v.clone();
            v[k] = x;
            assert!(check_run(&v, 2, &c, &mut Decisions::new()).is_err());
        }
    }
    #[test]
    fn hidden_class() {
        let (mut c, mut v) = sample();
        let mut d = Decisions::new();
        check_run(&v, 2, &c, &mut d).unwrap();
        v["plan"].as_array_mut().unwrap().swap(1, 2);
        c.classes[0] = Some(1);
        check_run(&v, 2, &c, &mut Decisions::new()).unwrap();
        assert!(
            check_run(&v, 2, &c, &mut d)
                .unwrap_err()
                .to_string()
                .contains("anticipation")
        );
    }
    #[test]
    fn missing_world() {
        assert!(
            finite_summary(b"")
                .unwrap_err()
                .to_string()
                .contains("missing 1650")
        );
        assert_eq!(universe().len(), 1650);
    }
    #[test]
    fn duplicate_key() {
        assert!(decode(br#"{"x":1,"x":2}"#).is_err());
    }
}
