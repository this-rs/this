use serde::Deserialize;
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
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
const ARMS: [&str; 5] = ["local", "safe6", "compact", "scoped", "informed"];
const CASES: &str = "0949719625065deced1aa849cffe0edc3a1e32113af842455657e5f8ecc73a3e";
const PACKETS: &str = "ac34f5046f7ee775edef61aba5314c7d6460849ec1ce8eeab88c9b5d8bd23414";
const VERSIONS: [&str; 2] = ["refinement-reserve/1", "conditional-reserve/1"];
const SLICE: usize = 1_000_000;
type Sample = (Option<usize>, Value);
type Samples = BTreeMap<(usize, usize, usize), Sample>;
type Identity = (usize, usize, bool, String);
type Prefix = (usize, bool, String, Vec<(usize, Option<usize>, bool)>);
struct Panel {
    cases: [Vec<Value>; 3],
    samples: Samples,
    blocked: BTreeSet<usize>,
    hash: String,
}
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
fn get(v: &Value, i: usize) -> Result<&Value> {
    arr(v)?.get(i).ok_or("index out of range".into())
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
fn digest(raw: &[u8]) -> String {
    Sha256::digest(raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn read(path: &Path) -> Result<Vec<u8>> {
    Ok(std::fs::read(path)?)
}
fn load(path: &Path) -> Result<Value> {
    decode(&read(path)?)
}
fn jsonl(raw: &[u8]) -> Result<Vec<Value>> {
    std::str::from_utf8(raw)?
        .lines()
        .map(|s| decode(s.as_bytes()))
        .collect()
}
fn canonical(v: &Value) -> Value {
    match v {
        Value::Object(o) => {
            let mut ks: Vec<_> = o.keys().collect();
            ks.sort();
            Value::Object(
                ks.into_iter()
                    .map(|k| (k.clone(), canonical(&o[k])))
                    .collect(),
            )
        }
        Value::Array(a) => Value::Array(a.iter().map(canonical).collect()),
        _ => v.clone(),
    }
}
fn encode(v: &Value, ordered: bool) -> Result<Vec<u8>> {
    Ok(if ordered {
        serde_json::to_vec(v)?
    } else {
        serde_json::to_vec(&canonical(v))?
    })
}
fn same(a: &Value, b: &Value, where_: &str) -> Result<()> {
    req(encode(a, false)? == encode(b, false)?, where_)
}
fn key(name: &str) -> Value {
    json!({"id":name,"version":1})
}
fn instrument(axis: usize, magnitude: bool) -> Value {
    let name = format!(
        "{}.{}",
        AXES[axis],
        if magnitude { "magnitude" } else { "challenge" }
    );
    let (phenomenon, unit) = [
        ("inclusive spending cap", "EUR cent"),
        ("uptake at excess supply", "nL"),
        ("peak vertical excursion", "mm"),
    ][axis];
    let operator = if magnitude {
        "reserved magnitude"
    } else {
        "inclusive threshold response"
    };
    json!({"key":key(&name),"schema":format!("peer/{name}/1"),"domain":phenomenon,"excludes":"unmodelled physics, free dialogue and intervention","operator":format!("{operator} / readings[value]"),"input_ports":[],"output":{"phenomenon":phenomenon,"unit":if magnitude{unit}else{"bit"},"scale":1,"resolution":1},"parameter":[0,0],"uncertainty":0,"kind":"Measured","cost":1,"max_age_ticks":0})
}
fn receipt(frame: &Value, spec: &Value) -> Result<Value> {
    let mut stamp = json!({"object":key(strval(field(frame,"object")?)?)});
    for k in ["context", "stream", "epoch", "capture", "tick", "hz"] {
        stamp[k] = field(frame, k)?.clone();
    }
    let payload = json!({"input":field(frame,"input")?,"readings":field(frame,"readings")?});
    let origin = json!({"stamp":stamp,"schema":field(spec,"schema")?,"digest":digest(&encode(&payload,false)?)});
    let request = json!({"instrument":field(spec,"key")?,"parameter":0,"parents":[]});
    let lineage = digest(&encode(&json!([origin, field(spec, "key")?, 0, []]), true)?);
    let value = field(frame, "readings")?
        .get("value")
        .map(optnum)
        .transpose()?
        .flatten();
    let reading = if let Some(value) = value {
        json!({"Ok":{"value":value,"uncertainty":0,"kind":"Measured"}})
    } else {
        json!({"Err":"missing frame channel"})
    };
    let binding = json!([
        [],
        origin,
        request,
        field(frame, "tick")?,
        reading,
        1,
        lineage,
        spec
    ]);
    Ok(
        json!({"origin":origin,"request":request,"executed_at":field(frame,"tick")?,"cost":1,"reading":reading,"lineage":lineage,"proof":digest(&encode(&binding,true)?)}),
    )
}
fn panel(directory: &Path, source: &Path) -> Result<Panel> {
    for (folder, ext, pin) in [("cases", "json", CASES), ("packets", "jsonl", PACKETS)] {
        let mut all = Vec::new();
        for a in AXES {
            all.extend(read(&source.join(format!("{folder}/{a}.{ext}")))?);
        }
        req(digest(&all) == pin, &format!("changed {folder}"))?;
    }
    let monitor = load(&directory.join("monitor.json"))?;
    same(
        &json!([
            field(&monitor, "schema")?,
            field(&monitor, "initial")?,
            field(&monitor, "units_left")?,
            field(&monitor, "steps_left")?
        ]),
        &json!(["this.monitor/1", [432, 0], 0, 0]),
        "monitor budget",
    )?;
    for f in ["diagnoses", "goals", "native_reports"] {
        same(
            field(&monitor, f)?,
            &json!([]),
            "unexpected monitor conclusions",
        )?;
    }
    let tools:Vec<_>=[1,0,2].into_iter().flat_map(|d|[false,true].into_iter().map(move|m|json!({"access":"allowed","contract":instrument(d,m),"effect":"local-read"}))).collect();
    same(
        field(&monitor, "tools")?,
        &json!(tools),
        "instrument contracts",
    )?;
    let receipts = arr(field(&monitor, "receipts")?)?;
    let rows = arr(field(&monitor, "rows")?)?;
    req(receipts.len() == 432 && rows.len() == 432, "receipt grid")?;
    let mut cases: [Vec<Value>; 3] = std::array::from_fn(|_| Vec::new());
    let mut samples = Samples::new();
    let mut gates = BTreeMap::new();
    let mut refs = Vec::new();
    for (d, axis) in AXES.iter().enumerate() {
        cases[d] = arr(&load(&source.join(format!("cases/{axis}.json")))?)?.clone();
        let packets = jsonl(&read(&source.join(format!("packets/{axis}.jsonl")))?)?;
        req(packets.len() == 144 && cases[d].len() == 24, axis)?;
        for (n, packet) in packets.iter().enumerate() {
            let case = n / 6;
            let probe = n % 6;
            let frame = field(packet, "frame")?;
            let oracle = field(packet, "oracle")?;
            let name = format!("{axis}/fresh-{case}-{probe}");
            same(
                &json!([
                    field(frame, "object")?,
                    field(frame, "stream")?,
                    field(frame, "version")?,
                    field(frame, "epoch")?
                ]),
                &json!([name, name, 1, 1]),
                &name,
            )?;
            let spec = instrument(d, probe == 4);
            let r = receipt(frame, &spec)?;
            let idx = d * 144 + n;
            same(&receipts[idx], &r, &format!("receipt {name}"))?;
            let value = field(frame, "readings")?
                .get("value")
                .map(optnum)
                .transpose()?
                .flatten();
            let missing = value.is_none();
            same(
                field(frame, "readings")?,
                &if missing {
                    json!({})
                } else {
                    json!({"value":oracle})
                },
                &format!("conflict {name}"),
            )?;
            let expected = json!({"receipt":idx,"object":name,"origin":field(&r,"origin")?,"cost":1,"proof":field(&r,"proof")?,"value":value,"status":if missing{"Refused"}else{"Measured"},"interval":value.map(|v|[v.to_string(),v.to_string()]),"decision":"Hold","epoch":1,"goal":null,"instrument":field(field(&spec,"key")?,"id")?,"revision":1,"version":1,"tick":field(frame,"tick")?,"uncertainty":0,"unit":field(field(&spec,"output")?,"unit")?,"reason":if missing{"missing frame channel"}else{""}});
            same(&rows[idx], &expected, &format!("monitor row {name}"))?;
            if d == 0 {
                let raw = field(frame, "input")?;
                let gate = field(raw, "gate")?;
                let numeric = num(field(gate, "numeric")?)?;
                req(
                    numeric <= 1 && (numeric == 1 || missing),
                    &format!("gate {name}"),
                )?;
                same(
                    gate,
                    &json!({"prefix":field(raw,"prefix")?,"numeric":numeric,"version":"brain/prior-budget/1"}),
                    &name,
                )?;
                if let Some(previous) = gates.get(&case) {
                    same(gate, previous, "changing gate")?;
                } else {
                    gates.insert(case, gate.clone());
                }
            } else {
                req(!missing, "missing physical reading")?;
            }
            if !missing {
                refs.push(json!({"receipt":idx,"agrees":true,"reference":{"source":key(&format!("external-{axis}")),"origin":field(&r,"origin")?,"request":field(&r,"request")?,"output":field(&spec,"output")?,"interval":[oracle,oracle]}}));
            }
            samples.insert((d, case, probe), (value, field(&r, "proof")?.clone()));
        }
        for (i, grid) in cases[d].iter().enumerate() {
            let n = samples[&(d, i, 4)].0;
            let mut cuts = arr(field(grid, "cuts")?)?.clone();
            cuts.push(field(grid, "novel")?.clone());
            req(cuts.len() == 5, "cut count")?;
            for (p, cut) in [0, 1, 2, 3, 5].into_iter().zip(cuts) {
                let cut = num(&cut)?;
                req(
                    samples[&(d, i, p)].0 == n.map(|n| usize::from(n >= cut)),
                    "ordinal disagreement",
                )?;
            }
        }
    }
    same(
        field(&monitor, "references")?,
        &json!(refs),
        "independent references",
    )?;
    let mut clocks = Vec::new();
    for r in receipts {
        clocks.push(encode(
            &json!([field(r, "origin")?, field(r, "executed_at")?]),
            false,
        )?);
    }
    let mut actual = arr(field(&monitor, "clocks")?)?
        .iter()
        .map(|v| encode(v, false))
        .collect::<Result<Vec<_>>>()?;
    clocks.sort();
    actual.sort();
    req(clocks == actual, "clocks")?;
    let blocked = gates
        .iter()
        .filter(|(_, v)| v["numeric"] == 0)
        .map(|(i, _)| *i)
        .collect();
    Ok(Panel {
        cases,
        samples,
        blocked,
        hash: digest(&encode(&monitor, false)?),
    })
}
fn preparation(raw: &[u8], versions: &[&str], worlds: usize) -> Result<Vec<Value>> {
    let reports = arr(&decode(raw)?)?.clone();
    req(reports.len() == 6 * versions.len(), "preparation size")?;
    let mut pins = BTreeSet::new();
    for (i, r) in reports.iter().enumerate() {
        let version = versions[i % versions.len()];
        same(
            &json!([
                field(r, "version")?,
                field(r, "reference")?,
                field(r, "worlds")?,
                field(r, "fallible")?,
                field(r, "matched")?
            ]),
            &json!([
                version,
                6,
                worlds,
                "brain",
                if version == VERSIONS[0] {
                    None
                } else {
                    Some(6)
                }
            ]),
            "preparation",
        )?;
        let pin = strval(field(r, "pin")?)?;
        req(
            pin.len() == 64
                && pin
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                && pins.insert(pin.to_owned()),
            "pin",
        )?;
        for v in obj(field(r, "preparation")?)?.values() {
            num(v)?;
        }
    }
    Ok(reports)
}
type Layout = ([usize; 3], Vec<(usize, usize)>, String);
fn layout(k: &Identity) -> Result<Layout> {
    let (i, r, rev, a) = k;
    req(*i < 288 && *r < 3, "invalid order")?;
    let mut ds = [*r, (*r + 1) % 3, (*r + 2) % 3];
    if *rev {
        ds.reverse()
    }
    let cuts: Vec<_> = if *rev {
        (0..4).rev().collect()
    } else {
        (0..4).collect()
    };
    let probes = cuts
        .iter()
        .flat_map(|p| ds.iter().map(move |d| (*d, *p)))
        .collect();
    Ok((
        ds,
        probes,
        format!(
            "{a}-{i}-{}-{}",
            usize::from(*rev),
            ds.map(|d| AXES[d]).join("-")
        ),
    ))
}
fn projection(
    entry: &Value,
    prior: &[usize],
    cut: usize,
    value: usize,
    reads: &[usize],
    where_: &str,
) -> Result<Vec<usize>> {
    let mut bins: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for v in prior {
        bins.entry(usize::from(*v > cut).to_string())
            .or_default()
            .push(*v);
    }
    let groups: Vec<_> = bins.iter().map(|(b, g)| json!([[b], g])).collect();
    let k = bins
        .keys()
        .position(|b| b == &value.to_string())
        .ok_or("impossible projection")?;
    let after = bins.values().nth(k).ok_or("missing class")?.clone();
    let cert = field(entry, "projection")?;
    same(
        field(field(cert, "evidence")?, "classes")?,
        &json!(groups),
        &format!("quotient {where_}"),
    )?;
    same(
        field(field(cert, "plan")?, "selected")?,
        &json!([k]),
        &format!("projection {where_}"),
    )?;
    let refuted: Vec<_> = prior
        .iter()
        .filter(|v| !after.contains(v))
        .copied()
        .collect();
    same(
        &json!([
            field(entry, "before")?,
            field(entry, "after")?,
            field(entry, "refuted")?,
            field(entry, "depends")?,
            field(entry, "invalidated")?,
            field(entry, "reuse")?
        ]),
        &json!([
            prior,
            after,
            refuted,
            reads,
            [],
            if after.len() == 1 {
                "NeedsReview"
            } else {
                "Explore"
            }
        ]),
        &format!("survivors {where_}"),
    )?;
    Ok(after)
}
fn refusal(
    entry: &Value,
    source: &Value,
    scoped: bool,
    certified: bool,
    where_: &str,
) -> Result<bool> {
    same(
        field(entry, "source")?,
        source,
        &format!("refusal {where_}"),
    )?;
    let wide = scoped && certified;
    if wide {
        req(
            entry.get("factor_wide") == Some(&json!(true)),
            &format!("missing structural proof {where_}"),
        )?;
    } else {
        req(
            entry.get("factor_wide").is_none(),
            &format!("unwarranted structural proof {where_}"),
        )?;
    }
    Ok(wide)
}
fn forecast(cuts: &[usize], novel: usize, live: &[usize]) -> Option<usize> {
    if live.iter().all(|k| *k > 0 && cuts[*k - 1] >= novel) {
        Some(1)
    } else if live.iter().all(|k| *k < 4 && cuts[*k] <= novel) {
        Some(0)
    } else {
        None
    }
}
fn experiment(domains: [usize; 3], case: usize, d: usize, p: usize) -> Value {
    let values: Vec<_> = (0..5)
        .map(|k| if p == 4 { k } else { usize::from(k > p) }.to_string())
        .collect();
    json!({"factor":domains.iter().position(|x|*x==d).unwrap(),"context":format!("{}/fresh-{case}-{p}",AXES[d]),"cost":1,"predictions":values})
}
#[derive(Clone, Copy)]
struct World {
    classes: [Option<usize>; 3],
    mode: usize,
}
fn worlds(report: &Value) -> Result<Vec<World>> {
    let n = num(field(report, "worlds")?)?;
    req(n == 275 || n == 300, "world count")?;
    let mut out = Vec::new();
    for mode in 0..if n == 300 { 4 } else { 3 } {
        let bs: Vec<_> = if mode < 2 {
            (0..5).map(Some).collect()
        } else {
            vec![None]
        };
        for b in bs {
            for d in 0..5 {
                for g in 0..5 {
                    out.push(World {
                        classes: [b, Some(d), Some(g)],
                        mode,
                    });
                }
            }
        }
    }
    Ok(out)
}
fn branch(p: World, d: usize, cut: usize, first: bool) -> Result<usize> {
    if d == 0 {
        if p.mode == 3 {
            return Ok(3);
        }
        if p.mode == 2 || (p.mode == 1 && first) {
            return Ok(2);
        }
    }
    Ok(usize::from(p.classes[d].ok_or("absent class")? > cut))
}
fn reserve(
    candidate: &Value,
    report: &Value,
    remaining: usize,
    counts: &[usize],
    where_: &str,
) -> Result<bool> {
    let proof = field(field(candidate, "allocation")?, "reserve")?;
    let branches = arr(field(proof, "branches")?)?;
    let mut sizes = Vec::new();
    let mut requirements = Vec::new();
    for b in branches {
        if b.is_null() {
            sizes.push(0);
        } else {
            sizes.push(num(field(b, "worlds")?)?);
            requirements.push(optnum(field(b, "need")?)?);
        }
    }
    req(sizes == counts, &format!("branches {where_}"))?;
    let need = if requirements.contains(&None) {
        None
    } else {
        Some(
            1 + requirements
                .into_iter()
                .flatten()
                .max()
                .ok_or("empty continuation")?,
        )
    };
    same(
        field(proof, "need")?,
        &json!(need),
        &format!("continuation depth {where_}"),
    )?;
    if remaining == 6 {
        same(
            field(proof, "optimum")?,
            get(field(report, "best")?, 6)?,
            &format!("root score {where_}"),
        )?;
    }
    req(need.is_none_or(|n| n > 0), where_)?;
    let margin = need
        .map(|n| -> Result<i64> {
            Ok(i64::try_from(remaining)?
                .checked_sub(i64::try_from(n)?)
                .ok_or("margin overflow")?)
        })
        .transpose()?;
    let allowed =
        encode(field(proof, "score")?, false)? == encode(field(proof, "optimum")?, false)?;
    same(
        &json!([
            field(proof, "version")?,
            field(proof, "remaining")?,
            field(proof, "margin")?,
            field(proof, "admissible")?
        ]),
        &json!([field(report, "version")?, remaining, margin, allowed]),
        &format!("reserve {where_}"),
    )?;
    req(
        !allowed || margin.is_some_and(|m| m >= 0),
        &format!("nonviable choice {where_}"),
    )?;
    Ok(allowed)
}
#[derive(Clone)]
struct State {
    live: Vec<usize>,
    steps: usize,
    checks: usize,
    search: usize,
    refusals: usize,
}
impl Default for State {
    fn default() -> Self {
        Self {
            live: (0..5).collect(),
            steps: 0,
            checks: 0,
            search: 0,
            refusals: 0,
        }
    }
}
struct Selection<'a> {
    unused: &'a BTreeSet<usize>,
    probes: &'a [(usize, usize)],
    states: &'a [State; 3],
    report: Option<&'a Value>,
    remaining: usize,
    gains: &'a BTreeMap<String, Vec<usize>>,
    possible: &'a [World],
}
fn selection(choice: &Value, cert: &Value, cx: Selection<'_>, where_: &str) -> Result<()> {
    let Selection {
        unused,
        probes,
        states,
        report,
        remaining,
        gains,
        possible,
    } = cx;
    let alternatives = field(choice, "alternatives")?;
    let pool = arr(field(alternatives, "pool")?)?;
    let empty = Vec::new();
    let excluded = match alternatives.get("excluded") {
        Some(v) => arr(v)?,
        None => &empty,
    };
    let mut ids = pool
        .iter()
        .chain(excluded)
        .map(|c| num(field(c, "probe")?))
        .collect::<Result<Vec<_>>>()?;
    ids.sort();
    req(
        ids == unused.iter().copied().collect::<Vec<_>>(),
        &format!("candidate coverage {where_}"),
    )?;
    let mut banned = BTreeSet::new();
    let mut optimum = None;
    for (i, c) in pool.iter().chain(excluded).enumerate() {
        let id = num(field(c, "probe")?)?;
        let (d, cut) = *probes.get(id).ok_or("probe index")?;
        let live = &states[d].live;
        req(!live.is_empty(), "empty candidate live")?;
        let z = live.iter().filter(|v| **v <= cut).count();
        let o = live.len() - z;
        let sizes: Vec<_> = [z, o].into_iter().filter(|x| *x > 0).collect();
        let n = live.len();
        let worst = *sizes.iter().max().unwrap();
        let square = sizes.iter().map(|x| x * x).sum::<usize>();
        same(
            &json!([field(c, "n")?, field(c, "worst")?, field(c, "separated")?]),
            &json!([n, worst, n * n - square]),
            &format!("partition {where_}"),
        )?;
        let mut methods = if sizes.len() == 1 {
            vec!["Refute"]
        } else {
            vec!["Diversify"]
        };
        if sizes.len() > 1 {
            if sizes.contains(&1) {
                methods.push("Refute")
            }
            if n < 5 {
                methods.push("Refine")
            }
        }
        same(
            field(c, "methods")?,
            &json!(methods),
            &format!("operators {where_}"),
        )?;
        let mut cost = 1000 * worst / n + 100 * square / (n * n) + 1;
        if let Some(report) = report {
            let allocation = field(c, "allocation")?;
            let penalty = if let Some(credit) = c.get("credit").filter(|x| !x.is_null()) {
                let units = num(field(credit, "units")?)?;
                req(
                    units > 0 && num(field(credit, "trials")?)? == units,
                    "credit trials",
                )?;
                let gain = num(field(credit, "gain")?)?;
                let p = 20usize.checked_sub(gain / units).ok_or("credit range")?;
                same(field(credit, "penalty")?, &json!(p), "credit penalty")?;
                p
            } else {
                21
            };
            cost =
                cost * 22 + penalty + 50000 * usize::from(boolean(field(allocation, "parked")?)?);
            let mut counts = vec![
                0;
                if num(field(report, "worlds")?)? == 300 {
                    4
                } else {
                    3
                }
            ];
            for p in possible {
                let b = branch(*p, d, cut, states[0].search == 0)?;
                counts[b] += 1;
            }
            let allowed = reserve(c, report, remaining, &counts, where_)?;
            let current = field(field(allocation, "reserve")?, "optimum")?;
            if let Some(optimum) = optimum {
                same(current, optimum, "candidate objective")?
            } else {
                optimum = Some(current);
            }
            if field(report, "version")? != VERSIONS[0] {
                req(allowed == (i < pool.len()), &format!("compaction {where_}"))?;
            } else if !allowed {
                banned.insert(i);
            }
        }
        same(field(c, "cost")?, &json!(cost), &format!("score {where_}"))?;
    }
    if report.is_none() || field(report.unwrap(), "version")? == VERSIONS[0] {
        req(excluded.is_empty(), "unexpected exclusion")?;
    }
    let plan = field(cert, "plan")?;
    let selected = arr(field(plan, "selected")?)?;
    req(selected.len() == 3, "selected arity")?;
    let a = num(&selected[0])?;
    let b = num(&selected[1])?;
    let k = num(&selected[2])?;
    let ops = arr(field(alternatives, "operators")?)?;
    req(ops.len() == 2, "operator arity")?;
    let left = arr(&ops[0])?;
    let right = arr(&ops[1])?;
    let names: Vec<_> = ["Diversify", "Refute", "Refine"]
        .into_iter()
        .filter(|name| {
            pool.iter().any(|c| {
                c["methods"]
                    .as_array()
                    .is_some_and(|ms| ms.contains(&json!(name)))
            })
        })
        .collect();
    let mut expected_left = Vec::new();
    for name in &names {
        let samples = gains.get(*name).map(Vec::as_slice).unwrap_or(&[]);
        let p = if samples.is_empty() {
            10
        } else {
            20usize
                .checked_sub(samples.iter().sum::<usize>() / samples.len())
                .ok_or("gain range")?
        };
        expected_left.push(json!([
            format!("{name}_v1"),
            p * if report.is_some() { 22 } else { 1 }
        ]));
    }
    same(&json!(left), &json!(expected_left), "operator prices")?;
    let mut expected_right = expected_left;
    expected_right.push(json!(["pass_v1", if report.is_some() { 264 } else { 12 }]));
    same(&json!(right), &json!(expected_right), "right operators")?;
    let mut forbidden = Vec::new();
    for slot in [0, 1] {
        for (u, m) in names.iter().enumerate() {
            for (j, c) in pool.iter().enumerate() {
                if !arr(field(c, "methods")?)?.contains(&json!(m)) {
                    forbidden.push(vec![(slot, u), (2, j)]);
                }
            }
        }
    }
    for j in 0..names.len() {
        forbidden.push(vec![(0, j), (1, j)]);
    }
    for j in &banned {
        forbidden.push(vec![(2, *j)]);
    }
    let mut actual = Vec::new();
    for clause in arr(field(alternatives, "forbidden")?)? {
        let mut c = Vec::new();
        for lit in arr(clause)? {
            let lit = arr(lit)?;
            req(lit.len() == 2, "clause literal")?;
            c.push((num(&lit[0])?, num(&lit[1])?));
        }
        actual.push(c);
    }
    actual.sort();
    forbidden.sort();
    req(actual == forbidden, &format!("prohibited choices {where_}"))?;
    req(
        a < left.len() && b < right.len() && k < pool.len(),
        "selected index",
    )?;
    same(
        field(&pool[k], "probe")?,
        field(choice, "probe")?,
        &format!("selected probe {where_}"),
    )?;
    let names_pair = [strval(get(&left[a], 0)?)?, strval(get(&right[b], 0)?)?];
    let chosen: Vec<_> = names_pair
        .into_iter()
        .filter_map(|m| m.strip_suffix("_v1"))
        .filter(|m| *m != "pass")
        .collect();
    same(field(choice, "methods")?, &json!(chosen), "methods")?;
    let mut costs = BTreeMap::new();
    for (j, c) in pool.iter().enumerate() {
        if banned.contains(&j) {
            continue;
        }
        let methods = arr(field(c, "methods")?)?;
        for (u, m) in left.iter().enumerate() {
            for (v, l) in right.iter().enumerate() {
                let mn = strval(get(m, 0)?)?;
                let ln = strval(get(l, 0)?)?;
                if mn != ln
                    && methods.contains(&json!(mn.trim_end_matches("_v1")))
                    && (ln == "pass_v1" || methods.contains(&json!(ln.trim_end_matches("_v1"))))
                {
                    costs.insert(
                        (u, v, j),
                        num(get(m, 1)?)? + num(get(l, 1)?)? + num(field(c, "cost")?)?,
                    );
                }
            }
        }
    }
    let selected_cost = costs.get(&(a, b, k)).ok_or("forbidden plan")?;
    let optimum = costs.values().min().ok_or("no admissible plan")?;
    same(
        &json!([field(plan, "cost")?, field(plan, "bound")?, selected_cost]),
        &json!([optimum, optimum, optimum]),
        &format!("minimum plan {where_}"),
    )
}
struct Audit {
    runs: usize,
    decisions: usize,
    projections: usize,
    refusals: usize,
    scoped: usize,
}
impl Audit {
    fn new() -> Self {
        Self {
            runs: 0,
            decisions: 0,
            projections: 0,
            refusals: 0,
            scoped: 0,
        }
    }
}
fn replay(
    directory: &Path,
    identity: &Identity,
    row: &Value,
    bank: &Panel,
    report: Option<&Value>,
    prefixes: &mut BTreeMap<Prefix, usize>,
    audit: &mut Audit,
) -> Result<()> {
    let (case, rotation, reverse, arm) = identity;
    let (domains, probes, slug) = layout(identity)?;
    let shift = *case / 24;
    let brain = *case % 24;
    let indices = [brain, (brain + shift) % 24, (brain + 2 * shift) % 24];
    let raw = read(&directory.join(format!("{slug}.json")))?;
    req(
        digest(&raw) == strval(field(row, "journal")?)?,
        &format!("checkpoint {slug}"),
    )?;
    let log = decode(&raw)?;
    if let Some(report) = report {
        same(field(&log, "schema")?, &json!(2), &slug)?;
        same(
            field(&log, "transfer")?,
            &json!({"steps":[0,1,2,3,4,5],"reserve":field(report,"version")?,"sources":[field(report,"pin")?]}),
            &slug,
        )?;
    } else {
        req(
            field(&log, "schema")? == &json!(1) && log.get("transfer").is_none(),
            &slug,
        )?;
    }
    let factors:Vec<_>=domains.iter().map(|d|json!({"id":AXES[*d],"scope":"Parameter","models":(0..5).map(|k|format!("crossings-{k}")).collect::<Vec<_>>()})).collect();
    let pool: Vec<_> = probes
        .iter()
        .map(|(d, p)| experiment(domains, indices[*d], *d, *p))
        .collect();
    same(
        field(&log, "study")?,
        &json!({"objective":format!("fresh/1/{slug}/{}",bank.hash),"revision":1,"policy":"Adaptive","factors":factors,"pool":pool,"grafts":[],"units":6,"steps":12*SLICE,"slice":SLICE,"lambda":1}),
        &format!("study {slug}"),
    )?;
    let mut states: [State; 3] = std::array::from_fn(|_| State::default());
    let mut reads: [Vec<usize>; 3] = std::array::from_fn(|_| Vec::new());
    let plan = arr(field(row, "plan")?)?;
    req(plan.len() == 6, "budget")?;
    let mut history = Vec::new();
    let mut gains: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut possible = report.map(worlds).transpose()?.unwrap_or_default();
    let policy = match arm.as_str() {
        "scoped" => "compact",
        "informed" => "local",
        a => a,
    };
    let scoped = matches!(arm.as_str(), "scoped" | "informed" | "dual");
    let mut unused: BTreeSet<_> = (0..12).collect();
    let events = arr(field(&log, "events")?)?;
    req(events.len() >= 6, "missing event")?;
    for (step, label) in plan.iter().enumerate() {
        let where_ = format!("{slug}/{step}");
        let event = obj(&events[step])?;
        req(event.len() == 1, &where_)?;
        let (tag, e) = event.iter().next().unwrap();
        let choice = if tag == "Refused" {
            field(e, "selection")?
        } else {
            e
        };
        let idx = num(field(choice, "probe")?)?;
        req(unused.contains(&idx), "repeated probe")?;
        let (d, p) = probes[idx];
        same(
            &json!([label, field(e, "cost")?]),
            &json!([format!("{}/{p}", AXES[d]), 1]),
            &where_,
        )?;
        let node = (*rotation, *reverse, policy.to_owned(), history.clone());
        if let Some(old) = prefixes.get(&node) {
            req(*old == idx, "anticipation")?;
        } else {
            prefixes.insert(node, idx);
        }
        let (value, source) = &bank.samples[&(d, indices[d], p)];
        let wide;
        let work;
        if let Some(value) = value {
            req(tag == "Acquire", "expected acquisition")?;
            wide = false;
            same(
                field(e, "sample")?,
                &json!({"source":source,"value":value.to_string()}),
                &format!("sample {where_}"),
            )?;
            work = vec![field(e, "selection")?, field(e, "projection")?];
        } else {
            req(tag == "Refused", "expected refusal")?;
            wide = refusal(
                e,
                source,
                scoped,
                d == 0 && bank.blocked.contains(&brain),
                &where_,
            )?;
            work = vec![field(choice, "certificate")?];
        }
        selection(
            choice,
            work[0],
            Selection {
                unused: &unused,
                probes: &probes,
                states: &states,
                report,
                remaining: 6 - step,
                gains: &gains,
                possible: &possible,
            },
            &where_,
        )?;
        if let Some(report) = report {
            let answer = value.unwrap_or(if wide && num(field(report, "worlds")?)? == 300 {
                3
            } else {
                2
            });
            let mut next = Vec::new();
            for point in possible {
                if branch(point, d, p, states[d].search == 0)? == answer
                    && !(wide && point.mode == 1)
                {
                    next.push(point);
                }
            }
            possible = next;
            req(!possible.is_empty(), "unsupported profile")?;
        }
        let out = &mut states[d];
        out.search += 1;
        out.refusals += usize::from(value.is_none());
        unused.remove(&idx);
        if wide {
            unused.retain(|i| probes[*i].0 != d);
        }
        history.push((idx, *value, wide));
        if let Some(value) = value {
            out.live = projection(e, &out.live, p, *value, &reads[d], &where_)?;
            reads[d].push(step);
            for name in arr(field(e, "methods")?)? {
                gains
                    .entry(strval(name)?.to_owned())
                    .or_default()
                    .push(20 * arr(field(e, "refuted")?)?.len() / arr(field(e, "before")?)?.len());
            }
            audit.projections += 1;
        } else {
            audit.refusals += 1;
            if wide {
                audit.scoped += 1;
            }
        }
        for cert in work {
            let s = num(field(cert, "steps")?)?;
            let c = num(field(cert, "checks")?)?;
            req(s <= SLICE && c <= SLICE, "work bound")?;
            out.steps += s;
            out.checks += c;
        }
        audit.decisions += 1;
    }
    let mut reviews = Vec::new();
    let mut outcomes = json!({});
    for d in domains {
        let c = &bank.cases[d][indices[d]];
        let cuts = arr(field(c, "cuts")?)?
            .iter()
            .map(num)
            .collect::<Result<Vec<_>>>()?;
        req(cuts.len() == 4, "cuts")?;
        let novel = num(field(c, "novel")?)?;
        let (numeric, source) = &bank.samples[&(d, indices[d], 4)];
        let (observed, proof) = &bank.samples[&(d, indices[d], 5)];
        let out = &states[d];
        let truth = numeric.map(|n| cuts.partition_point(|c| *c <= n));
        let predicted = if out.live.len() == 1 {
            Some(out.live[0])
        } else {
            None
        };
        if let (Some(p), Some(t)) = (predicted, truth) {
            req(p == t, "contradiction")?;
            reviews.push(json!({"Review":{"test":experiment(domains,indices[d],d,4),"sample":{"source":source,"value":t.to_string()},"depends":reads[d],"accepted":true,"affected":[]}}));
        }
        outcomes[AXES[d]] = json!({"live":out.live,"steps":out.steps,"checks":out.checks,"search":out.search,"refusals":out.refusals+usize::from(numeric.is_none())+usize::from(observed.is_none()),"conflicts":0,"class":predicted,"truth":truth,"qualified":predicted.is_some()&&truth==predicted,"forecast":forecast(&cuts,novel,&out.live),"observed":observed,"verification":[source,proof]});
    }
    same(
        &json!(events[6..]),
        &json!(reviews),
        &format!("audit {slug}"),
    )?;
    same(
        field(row, "outcomes")?,
        &outcomes,
        &format!("outcomes {slug}"),
    )?;
    same(
        &json!([field(row, "steps")?, field(row, "checks")?]),
        &json!([
            states.iter().map(|s| s.steps).sum::<usize>(),
            states.iter().map(|s| s.checks).sum::<usize>()
        ]),
        "work totals",
    )?;
    same(
        &json!([field(row, "remaining")?, field(row, "spent")?]),
        &json!([[0, 0], 12]),
        "cost",
    )?;
    audit.runs += 1;
    Ok(())
}
fn verify(root: &Path, source: &Path, full: bool, live: bool) -> Result<(Value, Runs)> {
    let dir = root.join("fresh");
    let bank = panel(&dir, source)?;
    let prep = read(&dir.join("preparation.json"))?;
    let reports = preparation(&prep, &VERSIONS, 275)?;
    let raw = read(&dir.join("runs.jsonl"))?;
    let mut keys = BTreeSet::new();
    let mut runs = Runs::new();
    let mut prefixes = BTreeMap::new();
    let mut audit = Audit::new();
    for row in jsonl(&raw)? {
        let k = (
            num(field(&row, "case")?)?,
            num(field(&row, "rotation")?)?,
            boolean(field(&row, "reverse")?)?,
            strval(field(&row, "arm")?)?.to_owned(),
        );
        req(
            k.0 < 24 && k.1 < 3 && ARMS.contains(&k.3.as_str()) && keys.insert(k.clone()),
            "invalid trial",
        )?;
        let report = match k.3.as_str() {
            "safe6" => Some(&reports[2 * (2 * k.1 + usize::from(k.2))]),
            "compact" | "scoped" => Some(&reports[2 * (2 * k.1 + usize::from(k.2)) + 1]),
            _ => None,
        };
        replay(&dir, &k, &row, &bank, report, &mut prefixes, &mut audit)?;
        runs.insert(k, row);
    }
    req(
        keys.len() == 720 && audit.runs == 720,
        "incomplete run matrix",
    )?;
    if full {
        let mut result = summarize(&runs, &ARMS, &["local", "informed"])?;
        result["preparation"] = json!(reports);
        result["recovery"] = recovery(&dir, &runs, &bank.blocked, "scoped")?;
        result["absent_numeric_gate"] = json!(bank.blocked);
        result["blocked_with_annotation"] = json!(
            bank.blocked
                .iter()
                .filter(|i| !bank.cases[0][**i]["cap"].is_null())
                .collect::<Vec<_>>()
        );
        result["sha256"] = json!({"cases":CASES,"packets":PACKETS,"monitor":bank.hash,"preparation":digest(&prep),"runs":digest(&raw)});
        if live {
            result["live"] = live_replay(&dir, &runs, &reports, &["local", "scoped"])?;
        }
        return Ok((result, runs));
    }
    Ok((
        json!({"reports":reports.len(),"native_runs":audit.runs,"decisions":audit.decisions,"projections":audit.projections,"refusals":audit.refusals,"scoped":audit.scoped,"blocked":bank.blocked,"sha256":{"cases":CASES,"packets":PACKETS,"monitor":bank.hash,"preparation":digest(&prep),"runs":digest(&raw)}}),
        runs,
    ))
}
fn main() -> Result<()> {
    let a: Vec<_> = std::env::args_os().skip(1).collect();
    if a.len() == 3 && a[2] == "--scale" {
        let result = scale_audit(Path::new(&a[0]), Path::new(&a[1]))?;
        println!("{}", serde_json::to_string_pretty(&canonical(&result))?);
        return Ok(());
    }
    if a.get(2).is_some_and(|x| x == "--dual") {
        let root = Path::new(&a[0]);
        let source = Path::new(&a[1]);
        let mut reference = root;
        let mut live = false;
        let mut i = 3;
        while i < a.len() {
            if a[i] == "--live" && !live {
                live = true;
                i += 1;
            } else if a[i] == "--reference" && i + 1 < a.len() {
                reference = Path::new(&a[i + 1]);
                i += 2;
            } else {
                return Err("invalid dual arguments".into());
            }
        }
        let result = dual_audit(root, source, reference, live)?;
        println!("{}", serde_json::to_string_pretty(&canonical(&result))?);
        req(
            boolean(&result["protected"]["local"])? && boolean(&result["protected"]["informed"])?,
            "dual lost information or a validated outcome",
        )?;
        return Ok(());
    }
    req(
        a.len() == 2 || (a.len() == 3 && (a[2] == "--full" || a[2] == "--live")),
        "usage: this-fresh-proof-audit <output-dir> <frozen-source-dir>",
    )?;
    let (out, _) = verify(
        Path::new(&a[0]),
        Path::new(&a[1]),
        a.len() == 3,
        a.get(2).is_some_and(|x| x == "--live"),
    )?;
    println!("{}", serde_json::to_string_pretty(&canonical(&out))?);
    Ok(())
}
type Runs = BTreeMap<Identity, Value>;
type Point = (String, usize, usize, bool);
fn order_keys() -> Vec<(usize, usize, bool)> {
    (0..24)
        .flat_map(|i| (0..3).flat_map(move |r| [false, true].into_iter().map(move |v| (i, r, v))))
        .collect()
}
fn labels(p: &BTreeSet<Point>) -> Vec<Value> {
    p.iter().map(|(d, i, r, v)| json!([d, i, r, v])).collect()
}
fn summarize(runs: &Runs, arms: &[&str], baselines: &[&str]) -> Result<Value> {
    let orders = order_keys();
    let mut totals = json!({});
    let mut passed: BTreeMap<(&str, &str), BTreeSet<Point>> = BTreeMap::new();
    let mut lives: BTreeMap<(&str, Point), BTreeSet<usize>> = BTreeMap::new();
    for &arm in arms {
        let mut costs = json!({"refusals":0,"search":0,"steps":0,"checks":0,"conflicts":0,"audits":orders.len()*6,"spent":0,"reserved_steps":orders.len()*12*SLICE,"audit_refusals":0});
        let mut correct: [BTreeSet<Point>; 2] = std::array::from_fn(|_| BTreeSet::new());
        let mut missing = [0usize; 2];
        let mut abstained = [0usize; 2];
        for &(i, r, v) in &orders {
            let row = runs
                .get(&(i, r, v, arm.into()))
                .ok_or("missing summary run")?;
            costs["spent"] = json!(num(&costs["spent"])? + num(field(row, "spent")?)?);
            for d in AXES {
                let point = (d.to_owned(), i, r, v);
                let o = field(field(row, "outcomes")?, d)?;
                let live = arr(field(o, "live")?)?
                    .iter()
                    .map(num)
                    .collect::<Result<BTreeSet<_>>>()?;
                lives.insert((arm, point.clone()), live);
                for k in ["refusals", "search", "steps", "checks", "conflicts"] {
                    costs[k] = json!(num(&costs[k])? + num(field(o, k)?)?);
                }
                costs["audit_refusals"] = json!(
                    num(&costs["audit_refusals"])?
                        + usize::from(field(o, "truth")?.is_null())
                        + usize::from(field(o, "observed")?.is_null())
                );
                for (n, (a, t)) in [("class", "truth"), ("forecast", "observed")]
                    .into_iter()
                    .enumerate()
                {
                    let answer = field(o, a)?;
                    let target = field(o, t)?;
                    if target.is_null() {
                        missing[n] += 1
                    } else if answer.is_null() {
                        abstained[n] += 1
                    } else if encode(answer, false)? == encode(target, false)? {
                        correct[n].insert(point.clone());
                    }
                }
            }
        }
        costs["search_refusals"] = json!(
            num(&costs["refusals"])?
                .checked_sub(num(&costs["audit_refusals"])?)
                .ok_or("negative refusal count")?
        );
        let mut scores = json!({});
        for (n, m) in ["class", "novel"].into_iter().enumerate() {
            let c = correct[n].len();
            let mut by = json!({});
            for d in AXES {
                by[d] = json!(correct[n].iter().filter(|p| p.0 == d).count());
            }
            scores[m] = json!({"correct":c,"unavailable":missing[n],"abstained":abstained[n],"wrong":orders.len()*3-missing[n]-abstained[n]-c,"by_axis":by});
            passed.insert((arm, m), correct[n].clone());
        }
        totals[arm] = json!({"costs":costs,"scores":scores});
    }
    let mut paired = json!({});
    for &arm in arms {
        let mut comparison = json!({});
        for &baseline in baselines {
            if arm == baseline {
                continue;
            }
            let mut lost_information = BTreeSet::new();
            let mut strict = 0;
            for &(i, r, v) in &orders {
                for d in AXES {
                    let p = (d.to_owned(), i, r, v);
                    let a = &lives[&(arm, p.clone())];
                    let b = &lives[&(baseline, p.clone())];
                    if !a.is_subset(b) {
                        lost_information.insert(p);
                    }
                    if a.is_subset(b) && a.len() < b.len() {
                        strict += 1;
                    }
                }
            }
            let mut delta =
                json!({"lost_information":labels(&lost_information),"strict_subsets":strict});
            for m in ["class", "novel"] {
                let a = &passed[&(arm, m)];
                let b = &passed[&(baseline, m)];
                let wins: BTreeSet<_> = a.difference(b).cloned().collect();
                let losses: BTreeSet<_> = b.difference(a).cloned().collect();
                let mut by = json!({});
                for d in AXES {
                    by[d] = json!({"wins":wins.iter().filter(|p|p.0==d).count(),"losses":losses.iter().filter(|p|p.0==d).count()});
                }
                delta[m] = json!({"wins":labels(&wins),"losses":labels(&losses),"by_axis":by,"net":i64::try_from(a.len())?-i64::try_from(b.len())?,"won":wins.len(),"lost":losses.len()});
            }
            comparison[baseline] = delta;
        }
        if ["safe6", "compact", "scoped"].contains(&arm) {
            let d = &mut comparison["local"];
            let criterion = !arr(&d["class"]["wins"])?.is_empty()
                && arr(&d["lost_information"])?.is_empty()
                && arr(&d["class"]["losses"])?.is_empty()
                && arr(&d["novel"]["losses"])?.is_empty();
            d["criterion"] = json!(criterion);
        }
        paired[arm] = comparison;
    }
    Ok(
        json!({"plans_per_arm":orders.len(),"matched_axes":orders.len()*3,"arms":totals,"paired":paired}),
    )
}
fn recovery(directory: &Path, runs: &Runs, blocked: &BTreeSet<usize>, arm: &str) -> Result<Value> {
    let case = *blocked.iter().next().ok_or("no blocked case")?;
    let k = (case, 1, false, arm.to_owned());
    let (_, probes, slug) = layout(&k)?;
    let raw = read(&directory.join(format!("{slug}.json")))?;
    let mut prefix = decode(&raw)?;
    let events = prefix["events"].as_array_mut().ok_or("missing events")?;
    req(events.len() >= 3, "prefix events")?;
    events.truncate(3);
    prefix["transfer"]["steps"] = json!([0, 1, 2]);
    let row = runs.get(&k).ok_or("missing recovery trial")?;
    let indices: Vec<_> = arr(field(row, "plan")?)?
        .iter()
        .map(|label| {
            let s = strval(label)?;
            probes
                .iter()
                .position(|(d, p)| format!("{}/{p}", AXES[*d]) == s)
                .ok_or("unknown recovery probe".into())
        })
        .collect::<Result<_>>()?;
    req(indices.len() == 6, "recovery plan budget")?;
    let mut record = load(&directory.join(format!(
            "recovery-{}.json",
            directory
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or("recovery directory name")?
        )))?;
    same(
        &record,
        &json!({"trial":slug,"before":indices[..3],"after":indices[3..],"prefix":digest(&encode(&prefix,true)?),"head":digest(&raw),"bytes":raw.len(),"durable_revisions":2,"prefix_remaining":[3,6*SLICE],"remaining":[0,0],"unguarded_rejected":true,"outcome":row}),
        "recovery",
    )?;
    record
        .as_object_mut()
        .ok_or("recovery object")?
        .shift_remove("outcome");
    Ok(record)
}
fn live_replay(control: &Path, runs: &Runs, reports: &[Value], arms: &[&str]) -> Result<Value> {
    let live = control.with_file_name(format!(
        "{}-live",
        control
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("live directory name")?
    ));
    req(
        read(&live.join("monitor.json"))? == read(&control.join("monitor.json"))?,
        "live monitor",
    )?;
    let direct: Vec<_> = reports
        .iter()
        .enumerate()
        .filter(|(i, _)| (i / (reports.len() / 6)).is_multiple_of(2))
        .map(|(_, r)| r.clone())
        .collect();
    same(
        &load(&live.join("preparation.json"))?,
        &json!(direct),
        "live preparation",
    )?;
    let mut expected: BTreeSet<_> = (0..24)
        .flat_map(|i| {
            arms.iter()
                .copied()
                .map(move |arm| (i, i % 3, false, arm.to_owned()))
        })
        .collect();
    let raw = read(&live.join("runs.jsonl"))?;
    let lines = jsonl(&raw)?;
    for row in &lines {
        let k = (
            num(field(row, "case")?)?,
            num(field(row, "rotation")?)?,
            boolean(field(row, "reverse")?)?,
            strval(field(row, "arm")?)?.to_owned(),
        );
        req(expected.remove(&k), "unexpected live trial")?;
        same(
            row,
            runs.get(&k).ok_or("missing native trial")?,
            "live result",
        )?;
        let file = format!("{}.json", layout(&k)?.2);
        req(
            read(&live.join(&file))? == read(&control.join(&file))?,
            "live journal",
        )?;
    }
    req(expected.is_empty(), "incomplete live replay")?;
    Ok(json!({"plans":lines.len(),"sha256":digest(&raw)}))
}

fn protected(delta: &Value) -> Result<bool> {
    Ok(arr(field(delta, "lost_information")?)?.is_empty()
        && arr(field(field(delta, "class")?, "losses")?)?.is_empty()
        && arr(field(field(delta, "novel")?, "losses")?)?.is_empty())
}
fn dual_audit(root: &Path, source: &Path, reference: &Path, live: bool) -> Result<Value> {
    let (original, mut controls) = verify(reference, source, true, live)?;
    let dir = root.join("dual");
    let bank = panel(&dir, source)?;
    same(
        &json!(bank.hash),
        field(field(&original, "sha256")?, "monitor")?,
        "changed panel",
    )?;
    let raw = read(&dir.join("preparation.json"))?;
    let reports = preparation(&raw, &["dual-reserve/1"], 300)?;
    let raw_runs = read(&dir.join("runs.jsonl"))?;
    let mut runs = Runs::new();
    let mut prefixes = BTreeMap::new();
    let mut audit = Audit::new();
    for row in jsonl(&raw_runs)? {
        let k = (
            num(field(&row, "case")?)?,
            num(field(&row, "rotation")?)?,
            boolean(field(&row, "reverse")?)?,
            strval(field(&row, "arm")?)?.to_owned(),
        );
        req(
            k.0 < 24 && k.1 < 3 && k.3 == "dual" && !runs.contains_key(&k),
            "invalid dual trial",
        )?;
        let report = &reports[2 * k.1 + usize::from(k.2)];
        replay(
            &dir,
            &k,
            &row,
            &bank,
            Some(report),
            &mut prefixes,
            &mut audit,
        )?;
        runs.insert(k, row);
    }
    req(
        runs.len() == 144 && audit.runs == 144,
        "incomplete dual run matrix",
    )?;
    controls.extend(runs.clone());
    let mut result = summarize(
        &controls,
        &["local", "informed", "scoped", "dual"],
        &["local", "informed", "scoped"],
    )?;
    let deltas = result["paired"]["dual"].clone();
    result["paired"] = json!({"dual":deltas});
    result["protected"] =
        json!({"local":protected(&deltas["local"])?,"informed":protected(&deltas["informed"])?});
    result["preparation"] = json!(reports);
    result["recovery"] = recovery(&dir, &runs, &bank.blocked, "dual")?;
    result["reference"] = field(&original, "sha256")?.clone();
    result["sha256"] =
        json!({"monitor":bank.hash,"preparation":digest(&raw),"runs":digest(&raw_runs)});
    if live {
        result["live"] = live_replay(&dir, &runs, &reports, &["dual"])?;
    }
    Ok(result)
}

fn increment(out: &mut Value, key: &str, v: usize) -> Result<()> {
    let old = out.get(key).map(num).transpose()?.unwrap_or(0);
    out[key] = json!(old.checked_add(v).ok_or("cumulative work overflow")?);
    Ok(())
}
fn scale_audit(root: &Path, source: &Path) -> Result<Value> {
    let dir = root.join("dual-scale");
    let bank = panel(&dir, source)?;
    let raw = read(&dir.join("preparation.json"))?;
    let reports = preparation(&raw, &["dual-reserve/1"], 300)?;
    req(
        raw == read(&root.join("dual/preparation.json"))?,
        "changed guard",
    )?;
    let arms = ["local", "informed", "dual"];
    let rr = read(&dir.join("runs.jsonl"))?;
    let mut runs = Runs::new();
    let mut prefixes = BTreeMap::new();
    let mut audit = Audit::new();
    for row in jsonl(&rr)? {
        let k = (
            num(field(&row, "case")?)?,
            num(field(&row, "rotation")?)?,
            boolean(field(&row, "reverse")?)?,
            strval(field(&row, "arm")?)?.to_owned(),
        );
        req(
            (24..288).contains(&k.0)
                && k.1 < 3
                && arms.contains(&k.3.as_str())
                && !runs.contains_key(&k),
            "invalid scale trial",
        )?;
        let report = if k.3 == "dual" {
            Some(&reports[2 * k.1 + usize::from(k.2)])
        } else {
            None
        };
        replay(&dir, &k, &row, &bank, report, &mut prefixes, &mut audit)?;
        runs.insert(k, row);
    }
    req(
        runs.len() == 11 * 144 * 3 && audit.runs == 11 * 144 * 3,
        "incomplete scale matrix",
    )?;
    let mut setup = json!({});
    for r in &reports {
        for (k, v) in obj(field(r, "preparation")?)? {
            increment(&mut setup, k, num(v)?)?;
        }
    }
    let mut work = json!({"local":{"steps":0,"checks":0},"informed":{"steps":0,"checks":0},"dual":{"steps":field(&setup,"steps")?,"checks":field(&setup,"checks")?}});
    let mut cumulative = Vec::new();
    for shift in 1..12 {
        let mut batch = Runs::new();
        for (i, r, v) in order_keys() {
            for a in arms {
                let row = runs
                    .get(&(i + 24 * shift, r, v, a.into()))
                    .ok_or("missing scale trial")?;
                batch.insert((i, r, v, a.into()), row.clone());
            }
        }
        let result = summarize(&batch, &arms, &arms[..2])?;
        for a in &arms[..2] {
            req(
                protected(field(field(field(&result, "paired")?, "dual")?, a)?)?,
                &format!("shift {shift} lost {a}"),
            )?;
        }
        for a in arms {
            let score = field(field(&result, "arms")?, a)?;
            for key in [
                "steps",
                "checks",
                "spent",
                "search_refusals",
                "audit_refusals",
            ] {
                increment(&mut work[a], key, num(field(field(score, "costs")?, key)?)?)?;
            }
            for (metric, stat) in obj(field(score, "scores")?)? {
                req(
                    num(field(stat, "wrong")?)? == 0,
                    &format!("shift {shift} contradicted {a}"),
                )?;
                increment(&mut work[a], metric, num(field(stat, "correct")?)?)?;
                for (axis, n) in obj(field(stat, "by_axis")?)? {
                    increment(&mut work[a], &format!("{metric}_{axis}"), num(n)?)?;
                }
            }
        }
        cumulative.push(json!({"shift":shift,"plans_per_arm":shift*144,"arms":work}));
    }
    Ok(json!({"preparation":setup,"cumulative":cumulative,"runs":digest(&rr),"monitor":bank.hash}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordered_struct_hash_is_not_canonical() {
        let x = json!({"z":1,"a":2});
        assert_ne!(
            digest(&encode(&x, true).unwrap()),
            digest(&encode(&x, false).unwrap())
        );
        assert_eq!(encode(&x, true).unwrap(), br#"{"z":1,"a":2}"#);
    }
    #[test]
    fn digest_binds_stimulus() {
        let packet = decode(include_bytes!("../test-fixture/brain-first-packet.json")).unwrap();
        let frame = &packet["frame"];
        let spec = instrument(0, false);
        let r = receipt(frame, &spec).unwrap();
        for (k, v) in [
            ("readings", json!({})),
            ("input", json!({})),
            ("tick", json!(100)),
            ("epoch", json!(2)),
        ] {
            let mut f = frame.clone();
            f[k] = v;
            let changed = receipt(&f, &spec).unwrap();
            assert_ne!(changed["lineage"], r["lineage"]);
            assert_ne!(changed["proof"], r["proof"]);
        }
    }
    #[test]
    fn scoped_refusal_requires_both() {
        for scoped in [false, true] {
            for proof in [false, true] {
                let ordinary = json!({"source":"receipt"});
                let wide = json!({"source":"receipt","factor_wide":true});
                let (expected, bad) = if scoped && proof {
                    (&wide, &ordinary)
                } else {
                    (&ordinary, &wide)
                };
                assert_eq!(
                    refusal(expected, &json!("receipt"), scoped, proof, "test").unwrap(),
                    scoped && proof
                );
                assert!(refusal(bad, &json!("receipt"), scoped, proof, "test").is_err());
                let mut bad = expected.clone();
                bad["source"] = json!("other");
                assert!(refusal(&bad, &json!("receipt"), scoped, proof, "test").is_err());
                bad = expected.clone();
                bad["factor_wide"] = json!(false);
                assert!(refusal(&bad, &json!("receipt"), scoped, proof, "test").is_err());
            }
        }
    }
    #[test]
    fn quotient_and_dependencies() {
        let entry = json!({"before":[2,3,4],"after":[3,4],"refuted":[2],"depends":[0],"invalidated":[],"reuse":"Explore","projection":{"evidence":{"classes":[[["0"],[2]],[["1"],[3,4]]]},"plan":{"selected":[1]}}});
        assert_eq!(
            projection(&entry, &[2, 3, 4], 2, 1, &[0], "test").unwrap(),
            vec![3, 4]
        );
        for (k, v) in [
            ("before", json!([3, 4])),
            ("after", json!([4])),
            ("depends", json!([])),
            ("refuted", json!([true])),
        ] {
            let mut e = entry.clone();
            e[k] = v;
            assert!(projection(&e, &[2, 3, 4], 2, 1, &[0], "test").is_err());
        }
        let mut e = entry.clone();
        e["projection"]["evidence"]["classes"]
            .as_array_mut()
            .unwrap()
            .reverse();
        assert!(projection(&e, &[2, 3, 4], 2, 1, &[0], "test").is_err());
    }
    #[test]
    fn forecast_consensus() {
        let cuts = [400, 800, 1600, 3200];
        assert_eq!(forecast(&cuts, 1200, &[3, 4]), Some(1));
        assert_eq!(forecast(&cuts, 1200, &[0, 1]), Some(0));
        assert_eq!(forecast(&cuts, 1200, &[2]), None);
        assert_eq!(forecast(&cuts, 1200, &[0, 1, 2, 3, 4]), None);
    }
}
#[cfg(test)]
mod more_tests {
    use super::*;
    #[test]
    fn compacted_stable_ids() {
        let optimum = json!({"isolated":477,"recovered":0});
        let report = json!({"version":VERSIONS[1],"worlds":275,"best":[null,null,null,null,null,null,optimum]});
        let candidate = |index: usize, allowed: bool| {
            let first = (1 + index / 3) * 25;
            let branch: Vec<_> = [first, 125 - first, 150]
                .into_iter()
                .map(|worlds| json!({"worlds":worlds,"need":if allowed{5}else{6}}))
                .collect();
            json!({"probe":index,"n":5,"worst":3,"separated":12,"methods":["Diversify"],"cost":14387,"allocation":{"parked":false,"reserve":{"version":VERSIONS[1],"remaining":6,"optimum":optimum,"need":if allowed{6}else{7},"margin":if allowed{0}else{-1},"score":if allowed{optimum.clone()}else{Value::Null},"admissible":allowed,"branches":branch}}})
        };
        let options = json!({"pool":[candidate(6,true)],"excluded":[candidate(3,false)],"operators":[[["Diversify_v1",220]],[["Diversify_v1",220],["pass_v1",264]]],"forbidden":[[[0,0],[1,0]]]});
        let cert = json!({"plan":{"selected":[0,1,0],"cost":14871,"bound":14871}});
        let (_, probes, _) = layout(&(0, 0, false, "compact".into())).unwrap();
        let states = std::array::from_fn(|_| State::default());
        let unused = BTreeSet::from([3, 6]);
        let gains = BTreeMap::new();
        let possible = worlds(&report).unwrap();
        let check = |o: Value, id| {
            selection(
                &json!({"alternatives":o,"probe":id,"methods":["Diversify"]}),
                &cert,
                Selection {
                    unused: &unused,
                    probes: &probes,
                    states: &states,
                    report: Some(&report),
                    remaining: 6,
                    gains: &gains,
                    possible: &possible,
                },
                "choice",
            )
        };
        check(options.clone(), 6).unwrap();
        assert!(check(options.clone(), 3).is_err());
        let mut o = options.clone();
        o["excluded"] = json!([]);
        assert!(check(o, 6).is_err());
        let mut o = options.clone();
        o["pool"][0]["allocation"]["reserve"]["margin"] = json!(-1);
        assert!(check(o, 6).is_err());
        let mut o = options.clone();
        o["pool"] = options["excluded"].clone();
        o["excluded"] = options["pool"].clone();
        assert!(check(o, 6).is_err());
        let mut o = options.clone();
        o["pool"][0]["allocation"]["reserve"]["branches"]
            .as_array_mut()
            .unwrap()
            .reverse();
        assert!(check(o, 6).is_err());
    }
    #[test]
    fn certified_and_transient_distinct() {
        let xs = worlds(&json!({"worlds":300})).unwrap();
        let mut first = [0; 4];
        let mut next = [0; 4];
        for x in xs {
            let f = branch(x, 0, 1, true).unwrap();
            first[f] += 1;
            if f == 2 {
                next[branch(x, 0, 2, false).unwrap()] += 1;
            }
        }
        assert_eq!(first, [50, 75, 150, 25]);
        assert_eq!(next, [75, 50, 25, 0]);
    }
    #[test]
    fn paired_loss_not_hidden_by_equal_gain() {
        let undecided = json!({"live":[0,1],"truth":0,"observed":0,"forecast":null,"search":2,"steps":10,"checks":5,"refusals":0,"conflicts":0,"class":null});
        let mut solved = undecided.clone();
        solved["live"] = json!([0]);
        solved["class"] = json!(0);
        let mut runs = Runs::new();
        for (i, r, v) in order_keys() {
            for arm in ARMS {
                let mut outcomes = json!({"brain":undecided,"3d":undecided,"game":undecided});
                if (i, r, v) == (0, 0, false) {
                    outcomes[if arm == "scoped" { "game" } else { "3d" }] = solved.clone();
                }
                runs.insert(
                    (i, r, v, arm.into()),
                    json!({"outcomes":outcomes,"spent":12}),
                );
            }
        }
        let result = summarize(&runs, &ARMS, &["local", "informed"]).unwrap();
        for d in ["local", "informed"] {
            let x = &result["paired"]["scoped"][d];
            assert!(!protected(x).unwrap());
            assert_eq!(x["class"]["net"], 0);
            assert_eq!(x["class"]["wins"], json!([["game", 0, 0, false]]));
            assert_eq!(x["class"]["losses"], json!([["3d", 0, 0, false]]));
            assert_eq!(x["lost_information"], json!([["3d", 0, 0, false]]));
        }
        assert_eq!(result["paired"]["scoped"]["local"]["criterion"], false);
    }
}
