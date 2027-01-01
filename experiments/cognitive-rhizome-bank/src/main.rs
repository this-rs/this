//! Synthetic reusable rhizome bank. No network, active database, external
//! capability grants, model weights, or personal data. The independent oracle
//! never enters the knowledge store or the native solver's inputs.
use obrain_common::types::{NodeId, Value};
use obrain_engine::ObrainDB;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use this_descriptor::module::{ArgSource, ModuleDescriptor, UsageDesc, UsageStep};
use this_inert_generator::resolve::{self, Query, Theory};

type R<T> = Result<T, String>;
const ROOT: &str = "fictional-cognition-bank/1";
const FAMILIES: &[&str] = &[
    "chain",
    "reverse",
    "explicit_neg",
    "fork",
    "diamond",
    "cycle_unseeded",
    "signed_premise",
    "signed_conclusion",
    "contrapositive",
    "contradiction",
    "distractor",
    "multi_negation_chain",
];
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn encode(v: &impl Serialize) -> R<String> {
    serde_json::to_string(v).map_err(err)
}
fn digest(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn decode<T: for<'a> Deserialize<'a>>(s: &str) -> R<T> {
    serde_json::from_str(s).map_err(err)
}
fn text(x: &Value) -> R<String> {
    match x {
        Value::String(s) => Ok(s.to_string()),
        _ => Err("expected string in exact readback".into()),
    }
}
#[derive(Clone, Debug)]
struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn uniform(&mut self) -> f64 {
        f64::from(self.next()) / 4294967296.0
    }
    fn symbol(&mut self, used: &mut BTreeSet<String>) -> String {
        loop {
            let name: String = (0..10)
                .map(|_| char::from(b'a' + (self.next() % 26) as u8))
                .collect();
            if used.insert(name.clone()) {
                return name;
            }
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq)]
struct Lit {
    i: usize,
    t: bool,
}
fn lit(i: usize, t: bool) -> Lit {
    Lit { i, t }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq)]
struct Rule {
    a: Lit,
    b: Lit,
}
fn rule(a: Lit, b: Lit) -> Rule {
    Rule { a, b }
}
#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
struct Claim {
    subject: String,
    pred: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
struct World {
    id: String,
    family: String,
    split: String,
    schema: String,
    props: Vec<Claim>,
    facts: Vec<Lit>,
    rules: Vec<Rule>,
    query: usize,
}
fn world(f: &str, k: usize, rng: &mut Rng, used: &mut BTreeSet<String>) -> R<World> {
    let split = if FAMILIES[..4].contains(&f) {
        "train"
    } else {
        "heldout"
    };
    let id = format!("{split}:{f}:{k:03}");
    let size = if f == "chain" {
        3 + (rng.next() % 5) as usize
    } else {
        5
    };
    let entity = rng.symbol(used);
    let other = rng.symbol(used);
    let mut props = (0..size)
        .map(|i| Claim {
            subject: format!(
                "Le matériau {}",
                if f == "distractor" && i == 1 {
                    &other
                } else {
                    &entity
                }
            ),
            pred: rng.symbol(used),
        })
        .collect::<Vec<_>>();
    let p = |i| lit(i, true);
    let n = |i| lit(i, false);
    let (facts, rules, query) = match f {
        "chain" => (
            vec![p(0)],
            (0..size - 1).map(|i| rule(p(i), p(i + 1))).collect(),
            size - 1,
        ),
        "reverse" => (vec![p(1)], vec![rule(p(0), p(1))], 0),
        "explicit_neg" => (vec![n(0)], vec![], 0),
        "fork" => (
            vec![p(0)],
            vec![rule(p(0), p(1)), rule(p(0), p(2))],
            1 + (rng.next() % 2) as usize,
        ),
        "diamond" => (
            vec![p(0)],
            vec![
                rule(p(0), p(1)),
                rule(p(0), p(2)),
                rule(p(1), p(3)),
                rule(p(2), p(3)),
            ],
            3,
        ),
        "cycle_unseeded" => (
            vec![],
            vec![rule(p(0), p(1)), rule(p(1), p(2)), rule(p(2), p(0))],
            1,
        ),
        "signed_premise" => (vec![n(0)], vec![rule(n(0), p(1))], 1),
        "signed_conclusion" => (vec![p(0)], vec![rule(p(0), n(1))], 1),
        "contrapositive" => (vec![n(1)], vec![rule(p(0), p(1))], 0),
        "contradiction" => (vec![p(0), n(0)], vec![], 0),
        "distractor" => {
            props[1].pred = props[0].pred.clone();
            (vec![p(1)], vec![], 0)
        }
        "multi_negation_chain" => (vec![n(0)], vec![rule(n(0), n(1)), rule(n(1), p(2))], 2),
        _ => return Err("unregistered schema".into()),
    };
    Ok(World {
        id,
        family: f.into(),
        split: split.into(),
        schema: format!("schema:{f}"),
        props,
        facts,
        rules,
        query,
    })
}
#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
struct Oracle {
    models: usize,
    yes: usize,
    no: usize,
    verdict: String,
}
fn independent(w: &World) -> R<Oracle> {
    if w.props.len() > 16 || w.query >= w.props.len() {
        return Err("oracle budget".into());
    }
    let test = |bits: usize, l: Lit| (bits & (1 << l.i) != 0) == l.t;
    let (mut yes, mut no) = (0, 0);
    for bits in 0..(1usize << w.props.len()) {
        if w.facts.iter().any(|&p| !test(bits, p))
            || w.rules.iter().any(|r| test(bits, r.a) && !test(bits, r.b))
        {
            continue;
        }
        if bits & (1 << w.query) != 0 {
            yes += 1;
        } else {
            no += 1;
        }
    }
    let verdict = if yes + no == 0 {
        "conflict"
    } else if yes == 0 {
        "ruled_out"
    } else if no == 0 {
        "follows"
    } else {
        "open"
    };
    Ok(Oracle {
        models: yes + no,
        yes,
        no,
        verdict: verdict.into(),
    })
}
fn native(w: &World) -> R<Json> {
    let mut t = Theory::new();
    let literals = (0..w.props.len())
        .map(|i| t.claim(&format!("p_{i}")))
        .collect::<R<Vec<_>>>()?;
    let signed = |p: Lit| if p.t { literals[p.i] } else { !literals[p.i] };
    let mut receipts = BTreeMap::new();
    for (i, p) in w.facts.iter().enumerate() {
        let it = t.known(signed(*p))?;
        receipts.insert(it.index(), format!("{}:fact:{i}", w.id));
    }
    for (i, r) in w.rules.iter().enumerate() {
        let it = t.implies(signed(r.a), signed(r.b))?;
        receipts.insert(it.index(), format!("{}:rule:{i}", w.id));
    }
    let ans = t.resolve(
        &Query {
            why: vec![literals[w.query]],
            ..Query::default()
        },
        resolve::Limits::DEFAULT,
    );
    if !ans.matches_theory(&t) {
        return Err("proof belongs to another theory".into());
    }
    let proof = ans.json(&t);
    let verdict = if !ans.known_holds() {
        "conflict"
    } else {
        proof["why"][0]["verdict"]
            .as_str()
            .ok_or("missing native verdict")?
    };
    // Proven implications/refutations must carry certain proof; open is a
    // separate state and no empirical confidence may make it certain.
    if matches!(verdict, "follows" | "ruled_out")
        && (proof["why"][0]["proved"] != true || proof["why"][0]["level"] != "certain")
    {
        return Err("non-certified conclusion presented as proof".into());
    }
    Ok(
        json!({"verdict":verdict,"proof":proof,"item_sources":receipts,
        "scope":"hard declared synthetic theory; not empirical truth"}),
    )
}
#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
struct NodeRow {
    key: String,
    role: String,
    payload: String,
    digest: String,
    token: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
struct EdgeRow {
    from: String,
    kind: String,
    to: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
struct Snapshot {
    nodes: Vec<NodeRow>,
    edges: Vec<EdgeRow>,
}
struct Bank<'a> {
    db: &'a ObrainDB,
    ids: BTreeMap<String, NodeId>,
    nodes: Vec<NodeRow>,
    edges: Vec<EdgeRow>,
}
impl<'a> Bank<'a> {
    fn new(db: &'a ObrainDB) -> Self {
        Self {
            db,
            ids: BTreeMap::new(),
            nodes: vec![],
            edges: vec![],
        }
    }
    fn add(
        &mut self,
        key: &str,
        role: &str,
        payload: &impl Serialize,
        token: Option<&str>,
    ) -> R<NodeId> {
        if self.ids.contains_key(key) {
            return Err("duplicate bank key".into());
        }
        let payload = encode(payload)?;
        let row = NodeRow {
            key: key.into(),
            role: role.into(),
            digest: digest(&payload),
            payload,
            token: token.unwrap_or("").into(),
        };
        let id = self.db.create_node_with_props(
            &["BankNode", role],
            [
                ("key", Value::from(key)),
                ("role", Value::from(role)),
                ("payload", Value::from(row.payload.clone())),
                ("digest", Value::from(row.digest.clone())),
                ("token", Value::from(token.unwrap_or(""))),
            ],
        );
        self.ids.insert(key.into(), id);
        self.nodes.push(row);
        Ok(id)
    }
    fn edge(&mut self, from: &str, kind: &str, to: &str) -> R<()> {
        const ALLOWED: &[&str] = &[
            "HAS_SCHEMA",
            "HAS_CASE",
            "HAS_CLAIM",
            "DECLARES",
            "ASSERTS",
            "PREMISE",
            "CONCLUSION",
            "ASKS",
            "HAS_RECEIPT",
        ];
        if !ALLOWED.contains(&kind) {
            return Err("unregistered relation".into());
        }
        let a = *self.ids.get(from).ok_or("missing source")?;
        let b = *self.ids.get(to).ok_or("missing target")?;
        self.db.create_edge(a, b, kind);
        self.edges.push(EdgeRow {
            from: from.into(),
            kind: kind.into(),
            to: to.into(),
        });
        Ok(())
    }
    fn expected(&self) -> Snapshot {
        let mut nodes = self.nodes.clone();
        nodes.sort();
        let mut edges = self.edges.clone();
        edges.sort();
        Snapshot { nodes, edges }
    }
}
fn snapshot(db: &ObrainDB) -> R<Snapshot> {
    let mut nodes = vec![];
    let r = db
        .execute("MATCH (n:BankNode) RETURN n.key,n.role,n.payload,n.digest,n.token")
        .map_err(err)?;
    for x in r.rows {
        let payload = text(&x[2])?;
        let hash = text(&x[3])?;
        if digest(&payload) != hash {
            return Err("payload hash differs".into());
        }
        nodes.push(NodeRow {
            key: text(&x[0])?,
            role: text(&x[1])?,
            payload,
            digest: hash,
            token: text(&x[4])?,
        });
    }
    let mut edges = vec![];
    let r = db
        .execute("MATCH (a:BankNode)-[r]->(b:BankNode) RETURN a.key,type(r),b.key")
        .map_err(err)?;
    for x in r.rows {
        edges.push(EdgeRow {
            from: text(&x[0])?,
            kind: text(&x[1])?,
            to: text(&x[2])?,
        });
    }
    nodes.sort();
    edges.sort();
    Ok(Snapshot { nodes, edges })
}
fn descriptor(f: &str) -> R<UsageDesc> {
    use ArgSource::{Param, Step};
    let u = UsageDesc {
        name: f.into(),
        label: None,
        params: vec!["case".into()],
        steps: vec![
            UsageStep {
                tool: "read_verified_case".into(),
                args: BTreeMap::from([(
                    "case".into(),
                    Param {
                        name: "case".into(),
                    },
                )]),
            },
            UsageStep {
                tool: "resolve_native".into(),
                args: BTreeMap::from([(
                    "case".into(),
                    Step {
                        index: 0,
                        field: "case".into(),
                    },
                )]),
            },
            UsageStep {
                tool: "seal_proof".into(),
                args: BTreeMap::from([(
                    "proof".into(),
                    Step {
                        index: 1,
                        field: "proof".into(),
                    },
                )]),
            },
        ],
    };
    let mut m = ModuleDescriptor::new("synthetic_cognitive_bank", "1.0.0");
    m.usages = vec![u.clone()];
    let errors = m.check_usages();
    if !errors.is_empty() {
        return Err(format!("invalid descriptor {}", errors[0].message));
    }
    Ok(u)
}
fn add_world(bank: &mut Bank<'_>, w: &World, token: &str) -> R<()> {
    bank.add(&w.id, "Case", w, Some(token))?;
    bank.edge(&w.schema, "HAS_CASE", &w.id)?;
    for (i, p) in w.props.iter().enumerate() {
        let key = format!("{}:claim:{i}", w.id);
        bank.add(&key, "Claim", &json!({"rank":i,"claim":p}), None)?;
        bank.edge(&w.id, "HAS_CLAIM", &key)?;
    }
    for (i, f) in w.facts.iter().enumerate() {
        let key = format!("{}:fact:{i}", w.id);
        bank.add(&key, "Fact", &json!({"rank":i,"literal":f}), None)?;
        bank.edge(&w.id, "DECLARES", &key)?;
        bank.edge(&key, "ASSERTS", &format!("{}:claim:{}", w.id, f.i))?;
    }
    for (i, r) in w.rules.iter().enumerate() {
        let key = format!("{}:rule:{i}", w.id);
        bank.add(&key, "Rule", &json!({"rank":i,"rule":r}), None)?;
        bank.edge(&w.id, "DECLARES", &key)?;
        bank.edge(&key, "PREMISE", &format!("{}:claim:{}", w.id, r.a.i))?;
        bank.edge(&key, "CONCLUSION", &format!("{}:claim:{}", w.id, r.b.i))?;
    }
    let key = format!("{}:question", w.id);
    bank.add(&key, "Question", &json!({"query":w.query}), None)?;
    bank.edge(&w.id, "DECLARES", &key)?;
    bank.edge(&key, "ASKS", &format!("{}:claim:{}", w.id, w.query))?;
    Ok(())
}
fn read_case(db: &ObrainDB, token: &str) -> R<World> {
    let hits = db.text_search("Case", "token", token, 1).map_err(err)?;
    if hits.len() != 1 {
        return Err("index did not find exact case".into());
    }
    let id = hits[0].0.0;
    let r = db
        .execute(&format!(
            "MATCH (c:Case) WHERE id(c) = {id} RETURN c.payload,c.token"
        ))
        .map_err(err)?;
    if r.rows.len() != 1 || text(&r.rows[0][1])? != token {
        return Err("index case identity mismatch".into());
    }
    let case: World = decode(&text(&r.rows[0][0])?)?;
    let claims = db
        .execute(&format!(
            "MATCH (c:Case)-[:HAS_CLAIM]->(p:Claim) WHERE id(c) = {id} RETURN p.payload"
        ))
        .map_err(err)?;
    let mut props = BTreeMap::new();
    for x in claims.rows {
        let j: Json = decode(&text(&x[0])?)?;
        let rank = j["rank"].as_u64().ok_or("claim rank")? as usize;
        if props
            .insert(
                rank,
                serde_json::from_value::<Claim>(j["claim"].clone()).map_err(err)?,
            )
            .is_some()
        {
            return Err("duplicate claim rank".into());
        }
    }
    let declarations = db
        .execute(&format!(
            "MATCH (c:Case)-[:DECLARES]->(p:BankNode) WHERE id(c) = {id} RETURN p.role,p.payload"
        ))
        .map_err(err)?;
    let mut facts = BTreeMap::new();
    let mut rules = BTreeMap::new();
    let mut query = None;
    for x in declarations.rows {
        let role = text(&x[0])?;
        let j: Json = decode(&text(&x[1])?)?;
        let rank = || {
            j["rank"]
                .as_u64()
                .map(|v| v as usize)
                .ok_or("declaration rank")
        };
        match role.as_str() {
            "Fact" => {
                if facts
                    .insert(
                        rank()?,
                        serde_json::from_value::<Lit>(j["literal"].clone()).map_err(err)?,
                    )
                    .is_some()
                {
                    return Err("duplicate fact rank".into());
                }
            }
            "Rule" => {
                if rules
                    .insert(
                        rank()?,
                        serde_json::from_value::<Rule>(j["rule"].clone()).map_err(err)?,
                    )
                    .is_some()
                {
                    return Err("duplicate rule rank".into());
                }
            }
            "Question" => {
                if query
                    .replace(j["query"].as_u64().ok_or("query rank")? as usize)
                    .is_some()
                {
                    return Err("duplicate query".into());
                }
            }
            _ => return Err("unexpected declaration".into()),
        }
    }
    let from_graph = World {
        props: props.into_values().collect(),
        facts: facts.into_values().collect(),
        rules: rules.into_values().collect(),
        query: query.ok_or("query absent")?,
        ..case.clone()
    };
    if from_graph != case {
        return Err("typed graph inconsistent with case manifest".into());
    }
    Ok(from_graph)
}

const CAL_ROOT: &str = "empirical-calibration:1";
const RATES: &[f64] = &[0.94, 0.80, 0.62, 0.48, 0.30, 0.15];
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Sample {
    id: String,
    source: String,
    truth: bool,
    report: bool,
    split: String,
}
fn source_key(i: usize) -> String {
    format!("source:{i}@1")
}
fn sample(r: &mut Rng, source: usize, rate: f64, split: &str, i: usize) -> Sample {
    let truth = r.uniform() < 0.5;
    let report = if r.uniform() < rate { truth } else { !truth };
    Sample {
        id: format!("cal:{split}:{source}:{i}"),
        source: source_key(source),
        truth,
        report,
        split: split.into(),
    }
}
fn forecast(s: &Sample, est: &BTreeMap<String, f64>, naive: bool) -> f64 {
    let q = if naive {
        0.9
    } else {
        *est.get(&s.source).unwrap_or(&0.5)
    };
    if s.report { q } else { 1.0 - q }
}
#[derive(Clone, Debug, Serialize)]
struct Metric {
    count: usize,
    brier: f64,
    log_loss: f64,
    ece: f64,
    coverage: f64,
    selective_accuracy: Option<f64>,
    wrong: usize,
    wrong_conflict: usize,
    conflicts: usize,
    conflict_accepted: usize,
    utility: f64,
}
fn metric(predictions: &[(f64, bool, bool)], threshold: f64, guard: f64) -> Metric {
    let (mut brier, mut log_loss, mut utility) = (0.0, 0.0, 0.0);
    let (
        mut accepted,
        mut correct,
        mut wrong,
        mut wrong_conflict,
        mut conflicts,
        mut conflict_accepted,
    ) = (0, 0, 0, 0, 0, 0);
    let mut bins = [(0usize, 0.0, 0.0); 10];
    for &(p, truth, conflict) in predictions {
        let y = if truth { 1.0 } else { 0.0 };
        brier += (p - y).powi(2);
        log_loss -= y * p.max(1e-12).ln() + (1.0 - y) * (1.0 - p).max(1e-12).ln();
        let b = (p * 10.0).floor().min(9.0) as usize;
        bins[b].0 += 1;
        bins[b].1 += p;
        bins[b].2 += y;
        let threshold = if conflict {
            threshold.max(guard)
        } else {
            threshold
        };
        let admit = p.max(1.0 - p) >= threshold;
        let valid = (p >= 0.5) == truth;
        accepted += usize::from(admit);
        correct += usize::from(admit && valid);
        wrong += usize::from(admit && !valid);
        wrong_conflict += usize::from(admit && !valid && conflict);
        conflicts += usize::from(conflict);
        conflict_accepted += usize::from(admit && conflict);
        utility += if admit {
            if valid {
                1.0
            } else if conflict {
                -4.0
            } else {
                -2.0
            }
        } else {
            -0.1
        };
    }
    let count = predictions.len();
    let denom = count.max(1) as f64;
    let ece = bins
        .iter()
        .filter(|(n, _, _)| *n > 0)
        .map(|(n, p, y)| (*n as f64 / denom) * (p / (*n as f64) - y / (*n as f64)).abs())
        .sum();
    Metric {
        count,
        brier: brier / denom,
        log_loss: log_loss / denom,
        ece,
        coverage: accepted as f64 / denom,
        selective_accuracy: if accepted == 0 {
            None
        } else {
            Some(correct as f64 / accepted as f64)
        },
        wrong,
        wrong_conflict,
        conflicts,
        conflict_accepted,
        utility: utility / denom,
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Report {
    source: String,
    report: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Pair {
    id: String,
    truth: bool,
    split: String,
    group: String,
    reports: [Report; 2],
    contradiction: bool,
}
fn pair(r: &mut Rng, split: &str, i: usize, group: &str) -> Pair {
    let truth = r.uniform() < 0.5;
    let stable = [0, 1, 3, 4, 5];
    let sources = if group == "shift" {
        [2, stable[(r.next() % 5) as usize]]
    } else if group == "unseen_source" {
        [6, stable[(r.next() % 5) as usize]]
    } else {
        let all = [0, 1, 2, 3, 4, 5];
        let a: &[usize] = if split == "validation" { &all } else { &stable };
        let j = r.next() as usize % a.len();
        let k = (j + 1 + r.next() as usize % (a.len() - 1)) % a.len();
        [a[j], a[k]]
    };
    let reports = sources.map(|s| {
        let rate = if s == 6 {
            0.75
        } else if s == 2 && group == "shift" {
            0.36
        } else {
            RATES[s]
        };
        Report {
            source: source_key(s),
            report: if r.uniform() < rate { truth } else { !truth },
        }
    });
    let contradiction = reports[0].report != reports[1].report;
    Pair {
        id: format!("pair:{split}:{group}:{i}"),
        truth,
        split: split.into(),
        group: group.into(),
        reports,
        contradiction,
    }
}
fn pair_forecast(x: &Pair, est: &BTreeMap<String, f64>, naive: bool) -> f64 {
    let odds = x
        .reports
        .iter()
        .map(|r| {
            let q = if naive {
                0.9
            } else {
                *est.get(&r.source).unwrap_or(&0.5)
            };
            let p = if r.report { q } else { 1.0 - q };
            p / (1.0 - p)
        })
        .product::<f64>();
    odds / (1.0 + odds)
}
fn load_calibration_estimates(db: &ObrainDB) -> R<BTreeMap<String, f64>> {
    let models = db
        .execute("MATCH (m:CalibrationVersion) RETURN m.payload")
        .map_err(err)?;
    let mut loaded = BTreeMap::new();
    for row in models.rows {
        let v: Json = decode(&text(&row[0])?)?;
        let source = v["source"].as_str().ok_or("model source")?.to_owned();
        let p = v["p_correct"].as_f64().ok_or("model probability")?;
        if v["source_version"] != 1 || loaded.insert(source, p).is_some() {
            return Err("model source version mismatch".into());
        }
    }
    Ok(loaded)
}
fn verify_estimate_bits(expected: &BTreeMap<String, f64>, loaded: &BTreeMap<String, f64>) -> R<()> {
    if loaded.len() != expected.len() {
        return Err("calibration model readback differs: source count".into());
    }
    for (source, p) in expected {
        let actual = loaded
            .get(source)
            .ok_or("calibration model readback differs: missing source")?;
        if actual.to_bits() != p.to_bits() {
            return Err(format!(
                "calibration model readback differs: {source}, expected bits {:016x}, read {:016x}",
                p.to_bits(),
                actual.to_bits()
            ));
        }
    }
    Ok(())
}
fn calibration(k: &mut Bank<'_>, a: &mut Bank<'_>) -> R<Json> {
    k.add(CAL_ROOT,"EmpiricalSchema",&json!({"scope":"empirical Bernoulli reporting, separate from hard formal axioms and permissions",
        "fit_seed":"0x42c8fa17","validation_seed":"0x8301bd64","heldout_seed":"0x15fe7e21","method":"Beta(1,1) posterior mean"}),None)?;
    k.edge(ROOT, "HAS_SCHEMA", CAL_ROOT)?;
    a.add(
        CAL_ROOT,
        "EmpiricalSchema",
        &json!({"scope":"sealed heldout evaluation only"}),
        None,
    )?;
    a.edge(ROOT, "HAS_RECEIPT", CAL_ROOT)?;
    let mut fit = Rng(0x42c8fa17);
    let mut val = Rng(0x8301bd64);
    let mut hold = Rng(0x15fe7e21);
    let mut validation = vec![];
    let mut heldout = vec![];
    for s in 0..RATES.len() {
        let key = source_key(s);
        k.add(
            &key,
            "EvidenceSource",
            &json!({"id":key,"version":1,"scope":"fictional reporting process"}),
            None,
        )?;
        k.edge(CAL_ROOT, "HAS_CASE", &key)?;
        for i in 0..64 {
            let x = sample(&mut fit, s, RATES[s], "fit", i);
            k.add(&x.id, "TrainingObservation", &x, None)?;
            k.edge(&key, "DECLARES", &x.id)?;
        }
        for i in 0..32 {
            let x = sample(&mut val, s, RATES[s], "validation", i);
            k.add(&x.id, "ValidationObservation", &x, None)?;
            k.edge(&key, "DECLARES", &x.id)?;
        }
        for i in 0..128 {
            let x = sample(
                &mut hold,
                s,
                if s == 2 { 0.36 } else { RATES[s] },
                "heldout",
                i,
            );
            heldout.push((if s == 2 { "shift" } else { "stable" }, x));
        }
    }
    let unknown = source_key(6);
    k.add(
        &unknown,
        "EvidenceSource",
        &json!({"id":unknown,"version":1,"scope":"unseen source; no fitted reliability"}),
        None,
    )?;
    k.edge(CAL_ROOT, "HAS_CASE", &unknown)?;
    for i in 0..128 {
        heldout.push(("unseen_source", sample(&mut hold, 6, 0.75, "heldout", i)));
    }
    let mut estimates = BTreeMap::new();
    for s in 0..RATES.len() {
        let key = source_key(s);
        let id = k.ids[&key].0;
        let r=k.db.execute(&format!("MATCH (n:EvidenceSource)-[:DECLARES]->(e:TrainingObservation) WHERE id(n) = {id} RETURN e.payload")).map_err(err)?;
        let mut rows = r
            .rows
            .iter()
            .map(|row| decode::<Sample>(&text(&row[0])?))
            .collect::<R<Vec<_>>>()?;
        rows.sort_by(|x, y| x.id.cmp(&y.id));
        if rows.len() != 64 || rows.iter().any(|x| x.split != "fit" || x.source != key) {
            return Err("fit split or identity mismatch".into());
        }
        let correct = rows.iter().filter(|x| x.truth == x.report).count();
        let estimate = (correct as f64 + 1.0) / (rows.len() as f64 + 2.0);
        estimates.insert(key.clone(), estimate);
        let id = format!("calibration:{key}");
        k.add(&id,"CalibrationVersion",&json!({"id":id,"source":key,"source_version":1,
            "method":"Beta(1,1) posterior mean","correct":correct,"total":rows.len(),"p_correct":estimate,
            "fit_digest":digest(&encode(&rows)?),"scope":"empirical probability, not proof"}),None)?;
        k.edge(&key, "HAS_RECEIPT", &id)?;
    }
    let loaded = load_calibration_estimates(k.db)?;
    verify_estimate_bits(&estimates, &loaded)?;
    let estimates = loaded;
    let r =
        k.db.execute("MATCH (e:ValidationObservation) RETURN e.payload")
            .map_err(err)?;
    for row in r.rows {
        let x: Sample = decode(&text(&row[0])?)?;
        if x.split != "validation" {
            return Err("validation split mismatch".into());
        }
        validation.push(x);
    }
    if validation.len() != 192 {
        return Err("validation count".into());
    }
    validation.sort_by(|x, y| x.id.cmp(&y.id));
    let val_pred = validation
        .iter()
        .map(|x| (forecast(x, &estimates, false), x.truth, false))
        .collect::<Vec<_>>();
    let mut candidates = [0.55, 0.65, 0.75, 0.85, 0.95]
        .into_iter()
        .map(|th| (th, metric(&val_pred, th, th).utility))
        .collect::<Vec<_>>();
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.total_cmp(&b.0)));
    let threshold = candidates[0].0;
    k.add("calibration:selection","SkillSelection",&json!({"version":1,"threshold":threshold,"candidates":candidates,"validation_digest":digest(&encode(&validation)?),"scope":"selected on train-validation only"}),None)?;
    k.edge(CAL_ROOT, "HAS_RECEIPT", "calibration:selection")?;
    for (group, x) in &heldout {
        k.add(
            &x.id,
            "EmpiricalObservation",
            &json!({"id":x.id,"source":x.source,"report":x.report,"split":"heldout","group":group}),
            None,
        )?;
        k.edge(&x.source, "DECLARES", &x.id)?;
        let id = format!("{}:receipt", x.id);
        a.add(
            &id,
            "CalibrationReceipt",
            &json!({"case":x.id,"truth":x.truth,"group":group,
            "baseline":forecast(x,&estimates,true),"calibrated":forecast(x,&estimates,false)}),
            None,
        )?;
        a.edge(CAL_ROOT, "HAS_RECEIPT", &id)?;
    }
    let mut groups = BTreeMap::new();
    for group in ["stable", "shift", "unseen_source", "all"] {
        let xs = heldout
            .iter()
            .filter(|(g, _)| group == "all" || *g == group)
            .map(|(_, x)| x)
            .collect::<Vec<_>>();
        let naive = xs
            .iter()
            .map(|x| (forecast(x, &estimates, true), x.truth, false))
            .collect::<Vec<_>>();
        let cal = xs
            .iter()
            .map(|x| (forecast(x, &estimates, false), x.truth, false))
            .collect::<Vec<_>>();
        groups.insert(group,json!({"naive":metric(&naive,threshold,threshold),"calibrated":metric(&cal,threshold,threshold)}));
    }
    let mut pv = Rng(0x7f31ae09);
    let mut ph = Rng(0x98c50e42);
    let generated_pairs = (0..192)
        .map(|i| pair(&mut pv, "validation", i, "stable"))
        .collect::<Vec<_>>();
    for x in &generated_pairs {
        k.add(&x.id, "ValidationObservation", x, None)?;
        k.edge(CAL_ROOT, "DECLARES", &x.id)?;
    }
    let id = k.ids[CAL_ROOT].0;
    let rows=k.db.execute(&format!("MATCH (r:EmpiricalSchema)-[:DECLARES]->(e:ValidationObservation) WHERE id(r) = {id} RETURN e.payload")).map_err(err)?;
    let mut pairs_v = rows
        .rows
        .iter()
        .map(|row| decode::<Pair>(&text(&row[0])?))
        .collect::<R<Vec<_>>>()?;
    pairs_v.sort_by(|x, y| x.id.cmp(&y.id));
    if pairs_v.len() != 192 || pairs_v.iter().any(|x| x.split != "validation") {
        return Err("paired validation split mismatch".into());
    }
    let val_p = pairs_v
        .iter()
        .map(|x| {
            (
                pair_forecast(x, &estimates, false),
                x.truth,
                x.contradiction,
            )
        })
        .collect::<Vec<_>>();
    let mut trials = vec![];
    for th in [0.55, 0.65, 0.75, 0.85, 0.95] {
        for guard in [th, 0.9, 1.0] {
            if guard >= th {
                trials.push((th, guard, metric(&val_p, th, guard).utility));
            }
        }
    }
    trials.sort_by(|a, b| {
        b.2.total_cmp(&a.2)
            .then(a.0.total_cmp(&b.0))
            .then(a.1.total_cmp(&b.1))
    });
    let policy = trials[0];
    k.add("calibration:paired-selection","SkillSelection",&json!({"version":1,"selected":policy,"trials":trials,
        "scope":"conditional independence synthetic only; contradiction error cost -4, ordinary -2, abstention -0.1",
        "validation_digest":digest(&encode(&pairs_v)?)}),None)?;
    k.edge(CAL_ROOT, "HAS_RECEIPT", "calibration:paired-selection")?;
    let mut pairs_h = vec![];
    for group in ["stable", "shift", "unseen_source"] {
        for i in 0..128 {
            pairs_h.push(pair(&mut ph, "heldout", i, group));
        }
    }
    for x in &pairs_h {
        k.add(&x.id,"EmpiricalObservation",&json!({"id":x.id,"split":"heldout","group":x.group,"reports":x.reports,"contradiction":x.contradiction}),None)?;
        k.edge(CAL_ROOT, "DECLARES", &x.id)?;
        let id = format!("{}:receipt", x.id);
        a.add(&id,"CalibrationReceipt",&json!({"case":x.id,"truth":x.truth,"group":x.group,"contradiction":x.contradiction,
            "baseline":pair_forecast(x,&estimates,true),"calibrated":pair_forecast(x,&estimates,false)}),None)?;
        a.edge(CAL_ROOT, "HAS_RECEIPT", &id)?;
    }
    let mut paired = BTreeMap::new();
    for group in ["stable", "shift", "unseen_source", "all", "conflicts_only"] {
        let xs = pairs_h
            .iter()
            .filter(|x| {
                group == "all" || (group == "conflicts_only" && x.contradiction) || x.group == group
            })
            .collect::<Vec<_>>();
        let n = xs
            .iter()
            .map(|x| (pair_forecast(x, &estimates, true), x.truth, x.contradiction))
            .collect::<Vec<_>>();
        let c = xs
            .iter()
            .map(|x| {
                (
                    pair_forecast(x, &estimates, false),
                    x.truth,
                    x.contradiction,
                )
            })
            .collect::<Vec<_>>();
        paired.insert(
            group,
            json!({"naive":metric(&n,0.75,0.75),"calibrated":metric(&c,policy.0,policy.1)}),
        );
    }
    Ok(
        json!({"fit":384,"validation":validation.len(),"heldout":heldout.len(),"estimates":estimates,
        "threshold":threshold,"groups":groups,"paired":{"validation":pairs_v.len(),"heldout":pairs_h.len(),"policy":policy,"groups":paired},
        "scope":"probabilities from independent synthetic evidence; heldout never used to update source versions, no confidence grants permissions or replaces proofs"}),
    )
}

fn publish_head(db: &ObrainDB, expected: &str, next: &str) -> R<bool> {
    // All values originate in this generator: a fixed sentinel or SHA-256.
    let valid =
        |s: &str| s == "unpublished" || (s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    if !valid(expected) || !valid(next) {
        return Err("invalid head digest".into());
    }
    let r=db.execute(&format!("MATCH (h:BankHead) WHERE h.key = 'publication' AND h.head = '{expected}' SET h.head = '{next}' RETURN h.head")).map_err(err)?;
    match r.rows.as_slice() {
        [] => Ok(false),
        [row] => Ok(text(&row[0])? == next),
        _ => Err("multiple publication heads".into()),
    }
}
fn read_head(db: &ObrainDB) -> R<String> {
    let r = db
        .execute("MATCH (h:BankHead) WHERE h.key = 'publication' RETURN h.head")
        .map_err(err)?;
    if r.rows.len() != 1 {
        return Err("publication head absent or ambiguous".into());
    }
    text(&r.rows[0][0])
}
fn execute(out: &Path, n: usize) -> R<Json> {
    if n == 0 || n > 1000 {
        return Err("cases per schema must be 1..1000".into());
    }
    std::fs::create_dir(out).map_err(|e| format!("output path must be NEW: {e}"))?;
    let kpath = out.join("knowledge.obrain");
    let apath = out.join("evaluation.obrain");
    let knowledge = ObrainDB::open_substrate(&kpath).map_err(err)?;
    let evaluation = ObrainDB::open_substrate(&apath).map_err(err)?;
    let mut k = Bank::new(&knowledge);
    let mut a = Bank::new(&evaluation);
    k.add(ROOT,"Rhizome",&json!({"scope":"fictional facts and typed schemas, no answers","train_seed":"0x9e3779b9","heldout_seed":"0x62b7451d"}),None)?;
    a.add(
        ROOT,
        "Rhizome",
        &json!({"scope":"sealed evaluator; never passed to candidate"}),
        None,
    )?;
    let mut used = BTreeSet::new();
    let mut train = Rng(0x9e3779b9);
    let mut heldout = Rng(0x62b7451d);
    let mut cases = Vec::new();
    for f in FAMILIES {
        let schema = format!("schema:{f}");
        k.add(&schema,"BoutureSchema",&json!({"version":1,"usage":descriptor(f)?,"split":if FAMILIES[..4].contains(f){"train"}else{"heldout"},"scope":"declared generator schema, not learned skill"}),None)?;
        k.edge(ROOT, "HAS_SCHEMA", &schema)?;
        for i in 0..n {
            let rng = if FAMILIES[..4].contains(f) {
                &mut train
            } else {
                &mut heldout
            };
            let w = world(f, i, rng, &mut used)?;
            let tok = format!("casecode{:06}", cases.len());
            add_world(&mut k, &w, &tok)?;
            cases.push((tok, w.id));
        }
    }
    knowledge.create_text_index("Case", "token").map_err(err)?;
    let mut totals = BTreeMap::<String, (usize, usize)>::new();
    let mut matches = 0usize;
    for (token, id) in &cases {
        let w = read_case(&knowledge, token)?;
        if w.id != *id {
            return Err("case identity crossed split".into());
        }
        let proof = native(&w)?; // Only the typed knowledge case enters This.
        let expected = independent(&w)?;
        let correct = proof["verdict"].as_str() == Some(expected.verdict.as_str());
        matches += usize::from(correct);
        let x = totals.entry(w.family.clone()).or_default();
        x.0 += 1;
        x.1 += usize::from(correct);
        let receipt = format!("{}:receipt", w.id);
        a.add(&receipt,"Receipt",&json!({"case":w.id,"split":w.split,"oracle":expected,"native":proof,"correct":correct,
            "steps":["read_verified_case","resolve_native","seal_proof"],"oracle_scope":"independent evaluator only"}),None)?;
        a.edge(ROOT, "HAS_RECEIPT", &receipt)?;
    }
    let calibration = calibration(&mut k, &mut a)?;
    let kexpect = k.expected();
    let aexpect = a.expected();
    if snapshot(&knowledge)? != kexpect || snapshot(&evaluation)? != aexpect {
        return Err("initial graph readback differs".into());
    }
    knowledge.flush_wal().map_err(err)?;
    evaluation.flush_wal().map_err(err)?;
    drop(k);
    drop(a);
    drop(knowledge);
    drop(evaluation);
    let knowledge = ObrainDB::open_substrate(&kpath).map_err(err)?;
    let evaluation = ObrainDB::open_substrate(&apath).map_err(err)?;
    let kafter = snapshot(&knowledge)?;
    let aafter = snapshot(&evaluation)?;
    if kafter != kexpect || aafter != aexpect {
        return Err("persistent reopen differs".into());
    }
    for (token, id) in &cases {
        if read_case(&knowledge, token)?.id != *id {
            return Err("reopened index differs".into());
        }
    }
    for n in &kafter.nodes {
        if n.role == "EmpiricalObservation" {
            let v: Json = decode(&n.payload)?;
            if v.get("truth").is_some() {
                return Err("heldout truth leaked into knowledge".into());
            }
        }
        if n.role == "Case" {
            let v: Json = decode(&n.payload)?;
            if v.get("oracle").is_some() || v.get("answer").is_some() {
                return Err("oracle leaked into case".into());
            }
        }
    }
    let kjson = encode(&kafter)?;
    let ajson = encode(&aafter)?;
    let publication = digest(&encode(
        &json!({"schema":ROOT,"knowledge":digest(&kjson),"evaluation":digest(&ajson)}),
    )?);
    // Publication is an isolated, single-writer conditional head update after
    // both stores were flushed and re-opened. This does not claim distributed
    // atomicity across the two stores or concurrent-writer isolation.
    let hpath = out.join("publication.obrain");
    let pubdb = ObrainDB::open_substrate(&hpath).map_err(err)?;
    pubdb.create_node_with_props(
        &["BankHead"],
        [
            ("key", Value::from("publication")),
            ("head", Value::from("unpublished")),
        ],
    );
    if !publish_head(&pubdb, "unpublished", &publication)?
        || publish_head(&pubdb, "unpublished", &digest("stale replacement"))?
    {
        return Err("conditional publication/stale head refusal failed".into());
    }
    pubdb.flush_wal().map_err(err)?;
    drop(pubdb);
    let pubdb = ObrainDB::open_substrate(&hpath).map_err(err)?;
    if read_head(&pubdb)? != publication {
        return Err("publication head lost after reopen".into());
    }
    std::fs::write(out.join("knowledge.json"), &kjson).map_err(err)?;
    std::fs::write(out.join("evaluation.json"), &ajson).map_err(err)?;
    let receipt = json!({"schema":ROOT,"cases":cases.len(),"train":4*n,"heldout":8*n,"correct":matches,
        "families":totals,"scope":"formal inference on fictional declared evidence; not open language, empirical truth, or evidence of learning",
        "knowledge":{"nodes":kafter.nodes.len(),"edges":kafter.edges.len(),"sha":digest(&kjson)},
        "evaluation":{"nodes":aafter.nodes.len(),"edges":aafter.edges.len(),"sha":digest(&ajson)},
        "persistent_reopen_exact":true,"text_index_reopened":true,"answers_in_knowledge":false,
        "calibration":calibration,"publication":{"head":publication,"stale_expected_refused":true,"reopened_exact":true,"scope":"single-writer conditional head, not cross-store atomicity or multiwriter proof"}});
    std::fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(&receipt).map_err(err)?,
    )
    .map_err(err)?;
    if matches != cases.len() {
        return Err("formal oracle discrepancy; archive preserved".into());
    }
    Ok(receipt)
}
fn main() -> R<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        return Err(
            "usage: this-cognitive-rhizome-bank NEW_OUTPUT_DIRECTORY CASES_PER_SCHEMA".into(),
        );
    }
    let count = args[1].parse::<usize>().map_err(err)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&execute(Path::new(&args[0]), count)?).map_err(err)?
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_calibration_posteriors_roundtrip_exactly() -> R<()> {
        // The persisted CI record for source:0@1 was 65/66 after 64/64
        // successes; default JSON parsing rounded it one ULP downward.
        let failed: Json = decode(r#"{"p_correct":0.9848484848484849}"#)?;
        assert_eq!(
            failed["p_correct"].as_f64().unwrap().to_bits(),
            (65f64 / 66.).to_bits()
        );
        for correct in 0..=64 {
            let p = (correct as f64 + 1.) / 66.;
            let row = encode(&json!({"correct":correct,"total":64,"p_correct":p}))?;
            let got: Json = decode(&row)?;
            assert_eq!(
                got["p_correct"].as_f64().unwrap().to_bits(),
                p.to_bits(),
                "correct={correct}"
            );
        }
        Ok(())
    }

    #[test]
    fn native_calibration_model_bits_survive_readback_and_reopen() -> R<()> {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(err)?
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "this-calibration-bits-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir(&dir).map_err(err)?;
        let db_path = dir.join("probe.obrain");
        let db = ObrainDB::open_substrate(&db_path).map_err(err)?;
        let mut bank = Bank::new(&db);
        let mut estimates = BTreeMap::new();
        for correct in 0..=64 {
            let source = format!("probe:{correct}@1");
            let id = format!("calibration:{source}");
            let p = (correct as f64 + 1.) / 66.;
            bank.add(&id,"CalibrationVersion",&json!({"id":id,"source":source,"source_version":1,
                "correct":correct,"total":64,"p_correct":p,"scope":"synthetic calibration readback regression"}),None)?;
            estimates.insert(source, p);
        }
        let expected = bank.expected();
        verify_estimate_bits(&estimates, &load_calibration_estimates(&db)?)?;
        assert_eq!(snapshot(&db)?, expected);
        db.flush_wal().map_err(err)?;
        drop(bank);
        drop(db);
        let db = ObrainDB::open_substrate(&db_path).map_err(err)?;
        assert_eq!(snapshot(&db)?, expected);
        verify_estimate_bits(&estimates, &load_calibration_estimates(&db)?)?;
        // Never allow an epsilon, wrong source, or stale model to pass.
        let mut bad = estimates.clone();
        let p = bad.get_mut("probe:64@1").unwrap();
        *p = f64::from_bits(p.to_bits() - 1);
        assert!(verify_estimate_bits(&estimates, &bad).is_err());
        bad.remove("probe:0@1");
        assert!(verify_estimate_bits(&estimates, &bad).is_err());
        drop(db);
        std::fs::remove_dir_all(&dir).map_err(err)?;
        Ok(())
    }

    #[test]
    fn topology_split_and_exact_solver_match_independent_models() {
        let mut used = BTreeSet::new();
        let mut train = Rng(0x9e3779b9);
        let mut heldout = Rng(0x62b7451d);
        for f in FAMILIES {
            descriptor(f).unwrap();
            for i in 0..8 {
                let w = world(
                    f,
                    i,
                    if FAMILIES[..4].contains(f) {
                        &mut train
                    } else {
                        &mut heldout
                    },
                    &mut used,
                )
                .unwrap();
                assert_eq!(
                    native(&w).unwrap()["verdict"],
                    independent(&w).unwrap().verdict
                );
            }
        }
    }
}
