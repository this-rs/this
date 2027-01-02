// External receipt verifier: no native solver/selector or producer dependency.
use super::*;
const BASE: [(&str, usize); 3] = [("local", 6), ("allocation", 6), ("learned", 6)];
const GUARDED: [(&str, usize); 5] = [
    ("safe6", 6),
    ("safe7", 7),
    ("safe8", 8),
    ("matched7", 7),
    ("matched8", 8),
];
const RESERVED: [(&str, usize); 7] = [
    ("safe6", 6),
    ("safe7", 7),
    ("safe8", 8),
    ("matched7", 7),
    ("matched8", 8),
    ("local7", 7),
    ("local8", 8),
];
const VERSION: &str = "refinement-reserve/1";
const SLICE: usize = 1_000_000;
const BANK: &str = "771a6c89001a82031fbb17213220918c31ef44e7f308d686cff3fc178d416bc0";
const REFERENCE: &str = "c621389b1a16493da6374f09fa72c587159d7f49478969fe3c338837dce82514";
type Order = (usize, usize, bool);
type Key = (usize, usize, bool, String);
type Runs = BTreeMap<Key, Value>;
type PrefixKey = (String, usize, bool, Vec<(String, Option<usize>)>);
type Prefixes = BTreeMap<PrefixKey, String>;
type Sample = (Option<usize>, Value);
type Samples = BTreeMap<(usize, usize, usize), Sample>;
struct Panel {
    cases: [Vec<Value>; 3],
    samples: Samples,
}
fn same(a: &Value, b: &Value, context: &str) -> Result<()> {
    req(a == b, context)
}
fn orders() -> Vec<Order> {
    (0..24)
        .flat_map(|i| (0..3).flat_map(move |r| [false, true].into_iter().map(move |v| (i, r, v))))
        .collect()
}
fn read_json(path: &Path) -> Result<Value> {
    decode(&read(path)?)
}
fn compact(v: &Value) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(v)?)
}
fn add(out: &mut Value, k: &str, n: usize) -> Result<()> {
    let old = num(field(out, k)?)?;
    out[k] = json!(old.checked_add(n).ok_or("counter overflow")?);
    Ok(())
}
fn hex64(v: &Value) -> Result<bool> {
    let s = strval(v)?;
    Ok(s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
}
fn get(v: &Value, i: usize) -> Result<&Value> {
    arr(v)?.get(i).ok_or("array index out of range".into())
}
fn bank(root: &Path, allocation: &Path) -> Result<Panel> {
    let mon = read_json(&root.join("monitor.json"))?;
    req(digest(&compact(&mon)?) == BANK, "changed Monitor view")?;
    let mut receipts = BTreeMap::new();
    for r in arr(field(&mon, "receipts")?)? {
        let id = strval(field(
            field(field(field(r, "origin")?, "stamp")?, "object")?,
            "id",
        )?)?;
        req(receipts.insert(id, r).is_none(), "duplicate receipt")?;
    }
    req(receipts.len() == 432, "receipt matrix")?;
    for (manifest, signature) in [
        (
            "INPUTS",
            "40f819099a2958661f097fead37fe07c101c49e2087f0842c6196552e456933e",
        ),
        (
            "ACQUISITIONS",
            "14e4134e51a964d1072c3a804d7c7f92bd6146c70c7cae754f82398339dc92bc",
        ),
    ] {
        let raw = read(&allocation.join(manifest))?;
        req(digest(&raw) == signature, manifest)?;
        for line in std::str::from_utf8(&raw)?.lines() {
            let p: Vec<_> = line.split_whitespace().collect();
            req(p.len() == 2, "invalid manifest")?;
            req(digest(&read(&allocation.join(p[1]))?) == p[0], p[1])?;
        }
    }
    let mut cases: [Vec<Value>; 3] = std::array::from_fn(|_| Vec::new());
    let mut samples = Samples::new();
    for (i, d) in AXES.iter().enumerate() {
        cases[i] = arr(&read_json(&allocation.join(format!("cases/{d}.json")))?)?.clone();
        let packets = jsonl(&read(&allocation.join(format!("packets/{d}.jsonl")))?)?;
        req(packets.len() == 144 && cases[i].len() == 24, d)?;
        for (n, packet) in packets.iter().enumerate() {
            let case = n / 6;
            let probe = n % 6;
            let address = format!("{d}/holdout-{case}-{probe}");
            let receipt = receipts.get(address.as_str()).ok_or("missing receipt")?;
            let frame = field(packet, "frame")?;
            req(
                field(frame, "object")? == &json!(address)
                    && field(frame, "stream")? == &json!(address)
                    && field(receipt, "cost")? == &json!(1),
                &address,
            )?;
            let value = field(frame, "readings")?
                .get("value")
                .map(optnum)
                .transpose()?
                .flatten();
            if let Some(v) = value {
                same(
                    field(field(field(receipt, "reading")?, "Ok")?, "value")?,
                    &json!(v),
                    &address,
                )?;
                same(field(packet, "oracle")?, &json!(v), &address)?;
            } else {
                req(field(receipt, "reading")?.get("Err").is_some(), &address)?;
            }
            samples.insert((i, case, probe), (value, field(receipt, "proof")?.clone()));
        }
    }
    Ok(Panel { cases, samples })
}
fn layout(k: &Key) -> Result<([usize; 3], String)> {
    let (i, r, rev, a) = k;
    req(*r < 3 && *i < 24, "order outside domain")?;
    let mut ds = [*r, (*r + 1) % 3, (*r + 2) % 3];
    if *rev {
        ds.reverse();
    }
    Ok((
        ds,
        format!(
            "{a}-{i}-{}-{}",
            usize::from(*rev),
            ds.map(|d| AXES[d]).join("-")
        ),
    ))
}
fn experiment(domains: [usize; 3], case: usize, d: usize, p: usize) -> Value {
    let codes: Vec<_> = (0..5)
        .map(|k| if p == 4 { k } else { usize::from(k > p) }.to_string())
        .collect();
    json!({"factor":domains.iter().position(|x|*x==d).unwrap(),"context":format!("{}/holdout-{case}-{p}",AXES[d]),"cost":1,"predictions":codes})
}
fn preparation(raw: &[u8]) -> Result<Vec<Value>> {
    let reports = arr(&decode(raw)?)?.clone();
    req(reports.len() == 18, "preparation orders")?;
    let mut pins = BTreeSet::new();
    for (i, r) in reports.iter().enumerate() {
        let matched = [None, Some(7), Some(8)][i % 3];
        let expected = json!([VERSION, "brain", 275, 6, matched]);
        let actual = json!([
            field(r, "version")?,
            field(r, "fallible")?,
            field(r, "worlds")?,
            field(r, "reference")?,
            field(r, "matched")?
        ]);
        same(&actual, &expected, "preparation contract")?;
        let pin = field(r, "pin")?;
        req(
            hex64(pin)? && pins.insert(strval(pin)?.to_owned()),
            "preparation pin",
        )?;
    }
    Ok(reports)
}
fn guarded_choice(
    choice: &Value,
    certificate: &Value,
    unused: &BTreeSet<usize>,
    remaining: usize,
    root_score: &Value,
    where_: &str,
) -> Result<()> {
    let alternatives = field(choice, "alternatives")?;
    let pool = arr(field(alternatives, "pool")?)?;
    let ids = pool
        .iter()
        .map(|c| num(field(c, "probe")?))
        .collect::<Result<Vec<_>>>()?;
    req(
        ids == unused.iter().copied().collect::<Vec<_>>(),
        &format!("alternatives {where_}"),
    )?;
    let selected = num(get(field(field(certificate, "plan")?, "selected")?, 2)?)?;
    let candidate = pool.get(selected).ok_or("selected probe outside pool")?;
    same(
        field(candidate, "probe")?,
        field(choice, "probe")?,
        &format!("selected probe {where_}"),
    )?;
    let optimum = field(
        field(field(candidate, "allocation")?, "reserve")?,
        "optimum",
    )?;
    obj(optimum)?;
    if unused.len() == 12 {
        same(optimum, root_score, &format!("initial optimum {where_}"))?;
    }
    let mut banned = Vec::new();
    for (k, c) in pool.iter().enumerate() {
        let proof = field(field(c, "allocation")?, "reserve")?;
        let ctx = format!("{where_} alternative {k}");
        let need = optnum(field(proof, "need")?)?;
        req(need.is_none_or(|n| n > 0), &ctx)?;
        let margin = need
            .map(|n| -> Result<i64> {
                Ok(i64::try_from(remaining)?
                    .checked_sub(i64::try_from(n)?)
                    .ok_or("margin overflow")?)
            })
            .transpose()?;
        let allowed = field(proof, "score")? == optimum;
        same(
            &json!([
                field(proof, "version")?,
                field(proof, "remaining")?,
                field(proof, "margin")?,
                field(proof, "optimum")?,
                field(proof, "admissible")?
            ]),
            &json!([VERSION, remaining, margin, optimum, allowed]),
            &ctx,
        )?;
        if allowed {
            req(margin.is_some_and(|m| m >= 0), &ctx)?;
        } else {
            req(k != selected, &format!("inadmissible selection {ctx}"))?;
            banned.push((2, k));
        }
    }
    let mut unary = Vec::new();
    for clause in arr(field(alternatives, "forbidden")?)? {
        let a = arr(clause)?;
        if a.len() == 1 {
            let lit = arr(&a[0])?;
            req(lit.len() == 2, "invalid unary literal")?;
            unary.push((num(&lit[0])?, num(&lit[1])?));
        }
    }
    unary.sort();
    req(unary == banned, &format!("forbidden {where_}"))
}
struct ReplayContext<'a> {
    panel: &'a Panel,
    prefixes: &'a mut Prefixes,
    reports: Option<&'a [Value]>,
}
fn replay(
    directory: &Path,
    key: &Key,
    row: &Value,
    budget: usize,
    ctx: &mut ReplayContext<'_>,
) -> Result<()> {
    let panel = ctx.panel;
    let (case, rotation, reverse, arm) = key;
    let (domains, slug) = layout(key)?;
    let raw = read(&directory.join(format!("{slug}.json")))?;
    req(
        digest(&raw) == strval(field(row, "journal")?)?,
        &format!("checkpoint {slug}"),
    )?;
    let log = decode(&raw)?;
    if arm.starts_with("local") {
        req(
            field(&log, "schema")? == &json!(1) && log.get("transfer").is_none(),
            "foreign credit",
        )?;
    } else {
        req(
            field(&log, "schema")? == &json!(2)
                && !arr(field(field(&log, "transfer")?, "sources")?)?.is_empty(),
            "missing credit",
        )?;
        same(
            field(field(&log, "transfer")?, "steps")?,
            &json!((0..budget).collect::<Vec<_>>()),
            "credit steps",
        )?;
    }
    let report = if GUARDED.iter().any(|(a, _)| *a == arm) {
        let slot = if arm.starts_with("safe") {
            0
        } else {
            budget - 6
        };
        let report = ctx
            .reports
            .ok_or("missing reserve reports")?
            .get(3 * (2 * rotation + usize::from(*reverse)) + slot)
            .ok_or("missing reserve report")?;
        same(
            &json!([
                field(field(&log, "transfer")?, "reserve")?,
                field(field(&log, "transfer")?, "sources")?
            ]),
            &json!([VERSION, [field(report, "pin")?]]),
            "reserve source",
        )?;
        Some(report)
    } else {
        None
    };
    let thresholds: Vec<_> = if *reverse {
        (0..4).rev().collect()
    } else {
        (0..4).collect()
    };
    let probes: Vec<_> = thresholds
        .iter()
        .flat_map(|p| domains.iter().map(move |d| (*d, *p)))
        .collect();
    let factors:Vec<_>=domains.iter().map(|d|json!({"id":AXES[*d],"scope":"Parameter","models":(0..5).map(|k|format!("crossings-{k}")).collect::<Vec<_>>()})).collect();
    let pool: Vec<_> = probes
        .iter()
        .map(|(d, p)| experiment(domains, *case, *d, *p))
        .collect();
    same(
        field(&log, "study")?,
        &json!({"objective":format!("allocation/1/{slug}/{BANK}"),"revision":1,"policy":"Adaptive","factors":factors,"pool":pool,"grafts":[],"units":budget,"steps":2*SLICE*budget,"slice":SLICE,"lambda":1}),
        &format!("study {slug}"),
    )?;
    let plan = arr(field(row, "plan")?)?;
    req(
        plan.len() == budget
            && plan
                .iter()
                .map(strval)
                .collect::<Result<BTreeSet<_>>>()?
                .len()
                == budget,
        "budget or repeated purchase",
    )?;
    let events = arr(field(&log, "events")?)?;
    req(events.len() >= budget, "missing purchases")?;
    let mut reads: [Vec<usize>; 3] = std::array::from_fn(|_| Vec::new());
    let mut outcomes: [Value; 3] = std::array::from_fn(
        |_| json!({"live":[0,1,2,3,4],"steps":0,"checks":0,"search":0,"conflicts":0,"refusals":0}),
    );
    let mut history = Vec::new();
    let mut unused: BTreeSet<_> = (0..probes.len()).collect();
    for (n, label) in plan.iter().enumerate() {
        let where_ = format!("{slug} purchase {n}");
        let entry = obj(&events[n])?;
        req(entry.len() == 1, &where_)?;
        let (tag, e) = entry.iter().next().unwrap();
        let choice = if tag == "Refused" {
            field(e, "selection")?
        } else {
            e
        };
        let i = num(field(choice, "probe")?)?;
        let (d, p) = *probes.get(i).ok_or("probe index")?;
        same(field(e, "cost")?, &json!(1), &where_)?;
        let expected_label = format!("{}/{p}", AXES[d]);
        same(label, &json!(expected_label), &where_)?;
        let prefix = (arm.clone(), *rotation, *reverse, history.clone());
        if let Some(old) = ctx.prefixes.get(&prefix) {
            req(old == &expected_label, &where_)?;
        } else {
            ctx.prefixes.insert(prefix, expected_label.clone());
        }
        let (value, source) = panel
            .samples
            .get(&(d, *case, p))
            .ok_or("missing frozen sample")?;
        history.push((expected_label, *value));
        let out = &mut outcomes[d];
        add(out, "search", 1)?;
        let work = if let Some(value) = value {
            let before = arr(field(out, "live")?)?.clone();
            let after: Vec<_> = before
                .iter()
                .filter(|x| usize::from(x.as_u64().unwrap() as usize > p) == *value)
                .cloned()
                .collect();
            req(!after.is_empty() && tag == "Acquire", &where_)?;
            same(
                field(e, "sample")?,
                &json!({"source":source,"value":value.to_string()}),
                &where_,
            )?;
            let refuted: Vec<_> = before
                .iter()
                .filter(|x| !after.contains(x))
                .cloned()
                .collect();
            same(
                &json!([
                    field(e, "before")?,
                    field(e, "after")?,
                    field(e, "refuted")?,
                    field(e, "depends")?
                ]),
                &json!([before, after, refuted, reads[d]]),
                &where_,
            )?;
            reads[d].push(n);
            out["live"] = json!(after);
            vec![field(e, "selection")?, field(e, "projection")?]
        } else {
            req(tag == "Refused" && field(e, "source")? == source, &where_)?;
            add(out, "refusals", 1)?;
            vec![field(field(e, "selection")?, "certificate")?]
        };
        if let Some(report) = report {
            guarded_choice(
                choice,
                work[0],
                &unused,
                budget - n,
                get(field(report, "best")?, budget)?,
                &where_,
            )?;
        }
        req(unused.remove(&i), "repeated native probe")?;
        for cert in work {
            for k in ["steps", "checks"] {
                add(out, k, num(field(cert, k)?)?)?;
            }
            req(num(field(cert, "steps")?)? <= SLICE, &where_)?;
        }
    }
    let mut reviews = Vec::new();
    for d in domains {
        let c = &panel.cases[d][*case];
        let cuts = arr(field(c, "cuts")?)?
            .iter()
            .map(num)
            .collect::<Result<Vec<_>>>()?;
        req(cuts.len() == 4, "cut count")?;
        let novel = num(field(c, "novel")?)?;
        let out = &mut outcomes[d];
        let live = arr(field(out, "live")?)?
            .iter()
            .map(num)
            .collect::<Result<Vec<_>>>()?;
        req(!live.is_empty(), "empty surviving class")?;
        let (magnitude, numeric) = &panel.samples[&(d, *case, 4)];
        let (observed, novel_proof) = &panel.samples[&(d, *case, 5)];
        let truth = magnitude.map(|m| cuts.partition_point(|c| *c <= m));
        let singleton = if live.len() == 1 { Some(live[0]) } else { None };
        let forecast = if live[0] > 0 && cuts[live[0] - 1] >= novel {
            Some(1)
        } else if live[live.len() - 1] < 4 && cuts[live[live.len() - 1]] <= novel {
            Some(0)
        } else {
            None
        };
        if let (Some(single), Some(t)) = (singleton, truth) {
            req(single == t, "contradictory review")?;
            reviews.push(json!({"Review":{"test":experiment(domains,*case,d,4),"sample":{"source":numeric,"value":t.to_string()},"depends":reads[d],"accepted":true,"affected":[]}}));
        }
        out["class"] = json!(singleton);
        add(
            out,
            "refusals",
            usize::from(truth.is_none()) + usize::from(observed.is_none()),
        )?;
        out["truth"] = json!(truth);
        out["qualified"] = json!(truth.is_some() && singleton == truth);
        out["forecast"] = json!(forecast);
        out["observed"] = json!(observed);
        out["verification"] = json!([numeric, novel_proof]);
    }
    req(events[budget..] == reviews, "review")?;
    let mut expected = json!({});
    for (d, o) in outcomes.iter().enumerate() {
        expected[AXES[d]] = o.clone();
    }
    same(
        field(row, "outcomes")?,
        &expected,
        &format!("outcomes {slug}"),
    )?;
    for k in ["steps", "checks"] {
        let total = outcomes
            .iter()
            .map(|o| num(field(o, k)?))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .sum::<usize>();
        same(field(row, k)?, &json!(total), k)?;
    }
    same(
        &json!([field(row, "spent")?, field(row, "remaining")?]),
        &json!([budget + 6, [0, 0]]),
        "accounting",
    )
}
fn matrix(
    directory: &Path,
    orders: &[Order],
    arms: &[(&str, usize)],
    panel: &Panel,
    reports: Option<&[Value]>,
    reference: Option<&Runs>,
) -> Result<(Runs, String)> {
    let raw = read(&directory.join("runs.jsonl"))?;
    if arms == BASE {
        req(digest(&raw) == REFERENCE, "changed #737 orders")?;
    }
    let expected: BTreeSet<Key> = orders
        .iter()
        .flat_map(|&(i, r, v)| arms.iter().map(move |(a, _)| (i, r, v, a.to_string())))
        .collect();
    let mut runs = Runs::new();
    let mut prefixes = Prefixes::new();
    for row in jsonl(&raw)? {
        let key = (
            num(field(&row, "case")?)?,
            num(field(&row, "rotation")?)?,
            boolean(field(&row, "reverse")?)?,
            strval(field(&row, "arm")?)?.to_owned(),
        );
        req(
            expected.contains(&key) && !runs.contains_key(&key),
            "unexpected or duplicate producer key",
        )?;
        if let Some(reference) = reference {
            same(
                &row,
                reference.get(&key).ok_or("missing live reference")?,
                "live result",
            )?;
            let file = format!("{}.json", layout(&key)?.1);
            req(
                read(&directory.join(&file))?
                    == read(
                        &directory
                            .parent()
                            .ok_or("no parent")?
                            .join("reserved")
                            .join(&file),
                    )?,
                "different live proof",
            )?;
        } else {
            let budget = arms
                .iter()
                .find(|(a, _)| *a == key.3)
                .ok_or("unknown arm")?
                .1;
            replay(
                directory,
                &key,
                &row,
                budget,
                &mut ReplayContext {
                    panel,
                    prefixes: &mut prefixes,
                    reports,
                },
            )?;
        }
        runs.insert(key, row);
    }
    req(
        runs.keys().cloned().collect::<BTreeSet<_>>() == expected,
        "incomplete matrix",
    )?;
    Ok((runs, digest(&raw)))
}
fn summarize(runs: &Runs) -> Result<Value> {
    let orders = orders();
    let mut totals = json!({});
    let mut passed: BTreeMap<(String, usize, &str), BTreeSet<Order>> = BTreeMap::new();
    for (arm, budget) in BASE.into_iter().chain(RESERVED) {
        let label = if BASE.iter().any(|(a, _)| *a == arm) {
            format!("{arm}6")
        } else {
            arm.into()
        };
        let mut axes = json!({});
        let mut spent = 0;
        for (i, r, v) in &orders {
            spent += num(field(&runs[&(*i, *r, *v, arm.into())], "spent")?)?;
        }
        for (d, axis) in AXES.iter().enumerate() {
            let mut stats = json!({"search":0,"refusals":0,"steps":0,"checks":0,"conflicts":0,"audit_refusals":0});
            let mut correct: [BTreeSet<Order>; 2] = std::array::from_fn(|_| BTreeSet::new());
            let mut missing = [0usize; 2];
            let mut abstained = [0usize; 2];
            for &(i, r, v) in &orders {
                let o = field(field(&runs[&(i, r, v, arm.into())], "outcomes")?, axis)?;
                for k in ["search", "refusals", "steps", "checks", "conflicts"] {
                    add(&mut stats, k, num(field(o, k)?)?)?;
                }
                add(
                    &mut stats,
                    "audit_refusals",
                    usize::from(field(o, "truth")?.is_null())
                        + usize::from(field(o, "observed")?.is_null()),
                )?;
                for (n, (answer, target)) in [("class", "truth"), ("forecast", "observed")]
                    .into_iter()
                    .enumerate()
                {
                    let a = field(o, answer)?;
                    let t = field(o, target)?;
                    if t.is_null() {
                        missing[n] += 1;
                    } else if a.is_null() {
                        abstained[n] += 1;
                    } else if a == t {
                        correct[n].insert((i, r, v));
                    }
                }
            }
            stats["search_refusals"] = json!(
                num(&stats["refusals"])?
                    .checked_sub(num(&stats["audit_refusals"])?)
                    .ok_or("negative refusal count")?
            );
            for (n, metric) in ["class", "novel"].into_iter().enumerate() {
                let c = correct[n].len();
                stats[metric] = json!({"correct":c,"unavailable":missing[n],"abstained":abstained[n],"wrong":orders.len()-c-missing[n]-abstained[n]});
                passed.insert((label.clone(), d, metric), correct[n].clone());
            }
            axes[*axis] = stats;
        }
        let mut costs = json!({"spent":spent,"audits":6*orders.len(),"reserved_steps":2*SLICE*budget*orders.len()});
        let mut scores = json!({});
        for k in [
            "search",
            "refusals",
            "search_refusals",
            "audit_refusals",
            "steps",
            "checks",
            "conflicts",
        ] {
            let sum = AXES
                .iter()
                .map(|a| num(&axes[*a][k]))
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .sum::<usize>();
            costs[k] = json!(sum);
        }
        for m in ["class", "novel"] {
            for k in ["correct", "unavailable", "abstained", "wrong"] {
                let sum = AXES
                    .iter()
                    .map(|a| num(&axes[*a][m][k]))
                    .collect::<Result<Vec<_>>>()?
                    .into_iter()
                    .sum::<usize>();
                scores[m][k] = json!(sum);
            }
        }
        totals[&label] = json!({"axes":axes,"costs":costs,"scores":scores});
    }
    let mut paired = json!({});
    for (arm, budget) in GUARDED {
        let mut protected = BTreeMap::from([("local6".to_owned(), "local".to_owned())]);
        if arm.starts_with("matched") {
            protected.insert(format!("local{budget}"), format!("local{budget}"));
        }
        let mut report = json!({});
        for (label, local) in &protected {
            let mut strict = counts();
            for &(i, r, v) in &orders {
                for d in AXES {
                    let guarded = arr(&runs[&(i, r, v, arm.into())]["outcomes"][d]["live"])?;
                    let reference = arr(&runs[&(i, r, v, local.clone())]["outcomes"][d]["live"])?;
                    req(
                        guarded.iter().all(|x| reference.contains(x)),
                        "survivor loss",
                    )?;
                    add(&mut strict, d, usize::from(guarded.len() < reference.len()))?;
                }
            }
            report[format!("strict_subsets_vs_{label}")] = strict;
        }
        let baselines = BTreeSet::from([
            "local6".to_owned(),
            "learned6".to_owned(),
            format!("local{budget}"),
        ]);
        for baseline in baselines {
            let mut comparisons = json!({});
            for metric in ["class", "novel"] {
                let mut wins = Vec::new();
                let mut losses = Vec::new();
                let mut axes = json!({});
                for (d, axis) in AXES.iter().enumerate() {
                    let a = &passed[&(arm.into(), d, metric)];
                    let b = &passed[&(baseline.clone(), d, metric)];
                    let aa: Vec<_> = a
                        .difference(b)
                        .map(|(i, r, v)| json!([axis, i, r, v]))
                        .collect();
                    let bb: Vec<_> = b
                        .difference(a)
                        .map(|(i, r, v)| json!([axis, i, r, v]))
                        .collect();
                    axes[*axis] = json!({"gains":aa.len(),"regressions":bb.len()});
                    wins.extend(aa);
                    losses.extend(bb);
                }
                req(
                    !protected.contains_key(&baseline) || losses.is_empty(),
                    "protected class/novel loss",
                )?;
                comparisons[metric] = json!({"axes":axes,"gains":wins.len(),"regressions":losses.len(),"wins":wins,"losses":losses});
            }
            report[&baseline] = comparisons;
        }
        paired[arm] = report;
    }
    Ok(
        json!({"plans_per_arm":orders.len(),"matched_axes":3*orders.len(),"arms":totals,"paired":paired}),
    )
}
pub(super) fn verify(root: &Path, allocation: &Path, live: bool) -> Result<Value> {
    let panel = bank(root, allocation)?;
    let orders = orders();
    let (old, orders_sha) = matrix(&root.join("orders"), &orders, &BASE, &panel, None, None)?;
    let raw = read(&root.join("reserved/preparation.json"))?;
    let reports = preparation(&raw)?;
    let (new, reserved_sha) = matrix(
        &root.join("reserved"),
        &orders,
        &RESERVED,
        &panel,
        Some(&reports),
        None,
    )?;
    let mut all = old;
    all.extend(new.clone());
    let mut result = summarize(&all)?;
    result["sha256"] = json!({"orders":orders_sha,"reserved":reserved_sha,"monitor_compact":BANK,"preparation":digest(&raw)});
    result["preparation"] = json!(reports);
    if live {
        let (live, sha) = matrix(
            &root.join("reserved-live"),
            &[(6, 0, false), (6, 1, false), (15, 1, false), (21, 1, false)],
            &GUARDED,
            &panel,
            None,
            Some(&new),
        )?;
        req(
            read(&root.join("reserved-live/preparation.json"))? == raw,
            "different live preparation",
        )?;
        result["sha256"]["reserved_live"] = json!(sha);
        result["live_matches"] = json!(live.len());
    }
    Ok(result)
}
pub(super) fn guarded_mutations(log: &Value) -> Result<()> {
    let fourth = field(get(field(log, "events")?, 3)?, "Acquire")?;
    let unused = (0..12).filter(|i| ![3, 4, 5].contains(i)).collect();
    guarded_choice(
        fourth,
        field(fourth, "selection")?,
        &unused,
        3,
        &Value::Null,
        "case 15",
    )?;
    for f in ["need", "admissible", "clause"] {
        let mut event = fourth.clone();
        let choices = event
            .get_mut("alternatives")
            .ok_or("missing alternatives")?;
        let k = arr(field(choices, "pool")?)?
            .iter()
            .position(|p| p["probe"] == 7)
            .ok_or("missing excluded probe")?;
        if f == "clause" {
            let a = choices
                .get_mut("forbidden")
                .and_then(Value::as_array_mut)
                .ok_or("missing exclusions")?;
            let i = a
                .iter()
                .position(|x| x == &json!([[2, k]]))
                .ok_or("missing unary exclusion")?;
            a.remove(i);
        } else {
            choices["pool"][k]["allocation"]["reserve"][f] = json!(true);
        }
        req(
            guarded_choice(
                &event,
                field(&event, "selection")?,
                &unused,
                3,
                &Value::Null,
                "case 15",
            )
            .is_err(),
            "guarded mutation accepted",
        )?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn margin_and_hard_exclusion() {
        guarded_mutations(&decode(include_bytes!("../test-fixture/guarded-case15.json")).unwrap())
            .unwrap();
    }
}
