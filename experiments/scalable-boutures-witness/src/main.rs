//! Synthetic scalable local-pure expression DAG. Same UsageDesc, native This
//! proof and Obrain substrate as the bounded recursive witness (#688). No
//! production registry, code synthesis, external action or user data.
use num_bigint::BigUint;
use obrain_common::types::{NodeId, Value};
use obrain_engine::ObrainDB;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::time::Instant;
use this_descriptor::module::{ArgSource, ModuleDescriptor, UsageDesc, UsageStep};
use this_inert_generator::descent::{self, Below, Limits as DescentLimits, Question, Scales};
use this_inert_generator::resolve::{self, Query, Theory};

type R<T> = Result<T, String>;
const MODULUS: u32 = 257;
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Budget {
    nodes: usize,
    edges: usize,
    payload_bytes: usize,
    operations: usize,
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn encode(v: &impl Serialize) -> R<String> {
    serde_json::to_string(v).map_err(err)
}
fn decode<T: for<'a> Deserialize<'a>>(s: &str) -> R<T> {
    serde_json::from_str(s).map_err(err)
}
fn digest(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn text(x: &Value) -> R<String> {
    match x {
        Value::String(s) => Ok(s.to_string()),
        _ => Err("expected string".into()),
    }
}
fn integer(x: &Value) -> R<i64> {
    match x {
        Value::Int64(v) => Ok(*v),
        _ => Err("expected integer".into()),
    }
}
fn node_id(x: &Value) -> R<NodeId> {
    Ok(NodeId(u64::try_from(integer(x)?).map_err(err)?))
}
fn elapsed(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}
fn rss_hwm_kib() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    s.lines()
        .find(|l| l.starts_with("VmHWM:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
enum Scope {
    LocalPure,
    External,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
enum Op {
    Leaf { offset: u32 },
    Affine { factor: u32, offset: u32 },
    Join { offset: u32 },
}
impl Op {
    fn arity(self) -> usize {
        match self {
            Self::Leaf { .. } => 0,
            Self::Affine { .. } => 1,
            Self::Join { .. } => 2,
        }
    }
    fn valid(self) -> bool {
        match self {
            Self::Leaf { offset } | Self::Join { offset } => offset < MODULUS,
            Self::Affine { factor, offset } => factor < MODULUS && offset < MODULUS,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Spec {
    key: String,
    version: u32,
    scope: Scope,
    value_type: String,
    op: Op,
    deps: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Skill {
    spec: Spec,
    usage: UsageDesc,
}
#[derive(Clone)]
struct Entry {
    skill: Skill,
    active: bool,
    hash: String,
    payload: String,
}
type Registry = BTreeMap<String, Entry>;
fn descriptor(p: &Spec) -> R<UsageDesc> {
    use ArgSource::{Literal, Param, Step};
    let mut steps = Vec::new();
    for dep in &p.deps {
        steps.push(UsageStep {
            tool: "call_dependency".into(),
            args: BTreeMap::from([
                ("key".into(), Literal { value: json!(dep) }),
                (
                    "value".into(),
                    Param {
                        name: "value".into(),
                    },
                ),
            ]),
        });
    }
    let final_step = match p.op {
        Op::Leaf { offset } => UsageStep {
            tool: "leaf_offset".into(),
            args: BTreeMap::from([
                (
                    "value".into(),
                    Param {
                        name: "value".into(),
                    },
                ),
                (
                    "offset".into(),
                    Literal {
                        value: json!(offset),
                    },
                ),
            ]),
        },
        Op::Affine { factor, offset } => UsageStep {
            tool: "affine_residue".into(),
            args: BTreeMap::from([
                (
                    "value".into(),
                    Step {
                        index: 0,
                        field: "value".into(),
                    },
                ),
                (
                    "factor".into(),
                    Literal {
                        value: json!(factor),
                    },
                ),
                (
                    "offset".into(),
                    Literal {
                        value: json!(offset),
                    },
                ),
            ]),
        },
        Op::Join { offset } => UsageStep {
            tool: "join_residue".into(),
            args: BTreeMap::from([
                (
                    "left".into(),
                    Step {
                        index: 0,
                        field: "value".into(),
                    },
                ),
                (
                    "right".into(),
                    Step {
                        index: 1,
                        field: "value".into(),
                    },
                ),
                (
                    "offset".into(),
                    Literal {
                        value: json!(offset),
                    },
                ),
            ]),
        },
    };
    steps.push(final_step);
    let u = UsageDesc {
        name: "compose_residue".into(),
        label: None,
        params: vec!["value".into()],
        steps,
    };
    let mut module = ModuleDescriptor::new("synthetic_deep_composition", "1.0.0");
    module.usages = vec![u.clone()];
    let errors = module.check_usages();
    if !errors.is_empty() {
        return Err(format!("invalid UsageDesc: {}", errors[0].message));
    }
    Ok(u)
}
fn entry(spec: Spec) -> R<Entry> {
    let usage = descriptor(&spec)?;
    let skill = Skill { spec, usage };
    let payload = encode(&skill)?;
    Ok(Entry {
        skill,
        active: true,
        hash: digest(&payload),
        payload,
    })
}
fn key(shape: &str, depth: usize, i: usize, rev: u32) -> String {
    format!("{shape}:{depth}:{i}@{rev}")
}
fn build(shape: &str, depth: usize, rev: u32, b: Budget) -> R<Registry> {
    let count = depth.checked_add(1).ok_or("node count overflow")?;
    if count > b.nodes {
        return Err("generation exceeds explicit node budget".into());
    }
    let mut m = BTreeMap::new();
    for i in 0..=depth {
        let id = key(shape, depth, i, rev);
        let op = if i == 0 {
            Op::Leaf {
                offset: if rev == 1 { 5 } else { 7 },
            }
        } else if shape == "chain" || i == 1 {
            Op::Affine {
                factor: (i % 11 + 1) as u32,
                offset: (i % 13 + 1) as u32,
            }
        } else if shape == "shared_dag" {
            Op::Join {
                offset: (i % 13 + 1) as u32,
            }
        } else {
            return Err("unknown graph schema".into());
        };
        let deps = match op {
            Op::Leaf { .. } => vec![],
            Op::Affine { .. } => vec![key(shape, depth, i - 1, rev)],
            Op::Join { .. } => vec![key(shape, depth, i - 1, rev), key(shape, depth, i - 2, rev)],
        };
        let n = entry(Spec {
            key: id.clone(),
            version: rev,
            scope: Scope::LocalPure,
            value_type: "Residue257".into(),
            op,
            deps,
        })?;
        m.insert(id, n);
    }
    Ok(m)
}
fn oracle(shape: &str, depth: usize, rev: u32, x: u32) -> u32 {
    // Independent affine-form recurrence for this fixture only. It never
    // receives the graph, evaluator plan, receipts or dependency readbacks.
    let mut before = (1u32, if rev == 1 { 5u32 } else { 7u32 });
    let mut prior = (0u32, 0u32);
    for i in 1..=depth {
        let next = if shape == "chain" || i == 1 {
            let a = (i % 11 + 1) as u32;
            let b = (i % 13 + 1) as u32;
            (a * before.0 % MODULUS, (a * before.1 + b) % MODULUS)
        } else {
            (
                (before.0 + prior.0) % MODULUS,
                (before.1 + prior.1 + (i % 13 + 1) as u32) % MODULUS,
            )
        };
        prior = before;
        before = next;
    }
    (before.0 * x + before.1) % MODULUS
}
#[derive(Clone)]
struct Planned {
    key: String,
    hash: String,
    op: Op,
    deps: Vec<usize>,
}
struct Plan {
    order: Vec<Planned>,
    root: usize,
    depth: usize,
    edges: usize,
    bytes: usize,
    queue_max: usize,
    logical: BigUint,
}
fn plan(reg: &Registry, root: &str, b: Budget) -> R<Plan> {
    let mut todo = VecDeque::from([root.to_owned()]);
    let mut closure = BTreeSet::new();
    let mut indegrees = BTreeMap::new();
    let mut reverse = BTreeMap::<String, Vec<String>>::new();
    let (mut edges, mut bytes) = (0usize, 0usize);
    while let Some(k) = todo.pop_front() {
        if !closure.insert(k.clone()) {
            continue;
        }
        let e = reg.get(&k).ok_or("missing dependency")?;
        let s = &e.skill.spec;
        if !e.active
            || s.key != k
            || s.version == 0
            || s.scope != Scope::LocalPure
            || s.value_type != "Residue257"
            || !s.op.valid()
            || s.op.arity() != s.deps.len()
            || descriptor(s)? != e.skill.usage
            || digest(&e.payload) != e.hash
            || encode(&e.skill)? != e.payload
        {
            return Err("stale/scope/type/wiring refusal".into());
        }
        edges = edges.checked_add(s.deps.len()).ok_or("edge overflow")?;
        bytes = bytes.checked_add(e.payload.len()).ok_or("byte overflow")?;
        if closure.len() > b.nodes || edges > b.edges || bytes > b.payload_bytes {
            return Err("explicit closure budget exhausted".into());
        }
        indegrees.insert(k.clone(), s.deps.len());
        for dep in &s.deps {
            todo.push_back(dep.clone());
            reverse.entry(dep.clone()).or_default().push(k.clone());
        }
    }
    let mut ready = indegrees
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(k, _)| k.clone())
        .collect::<VecDeque<_>>();
    let mut maxq = ready.len();
    let mut order = Vec::<Planned>::new();
    let mut slots = BTreeMap::new();
    let mut depths = Vec::<usize>::new();
    let mut logical = Vec::<BigUint>::new();
    let mut logical_bytes = 0usize;
    while let Some(k) = ready.pop_front() {
        let e = &reg[&k];
        let s = &e.skill.spec;
        let deps = s
            .deps
            .iter()
            .map(|x| slots.get(x).copied().ok_or("topology error"))
            .collect::<Result<Vec<usize>, _>>()?;
        let depth = if deps.is_empty() {
            0
        } else {
            deps.iter()
                .map(|i| depths[*i])
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or("depth overflow")?
        };
        let mut expanded = BigUint::from(1u8);
        for &i in &deps {
            expanded += &logical[i];
        }
        let nbytes = usize::try_from(expanded.bits().div_ceil(8)).map_err(err)?;
        logical_bytes = logical_bytes
            .checked_add(nbytes)
            .ok_or("logical accounting overflow")?;
        if bytes.checked_add(logical_bytes).ok_or("budget overflow")? > b.payload_bytes {
            return Err("explicit logical-accounting byte budget exhausted".into());
        }
        slots.insert(k.clone(), order.len());
        depths.push(depth);
        logical.push(expanded);
        order.push(Planned {
            key: k.clone(),
            hash: e.hash.clone(),
            op: s.op,
            deps,
        });
        for parent in reverse.get(&k).into_iter().flatten() {
            let n = indegrees
                .get_mut(parent)
                .ok_or("reverse edge without node")?;
            *n = n.checked_sub(1).ok_or("indegree underflow")?;
            if *n == 0 {
                ready.push_back(parent.clone());
            }
        }
        maxq = maxq.max(ready.len());
    }
    if order.len() != closure.len() {
        return Err("executable cycle refused".into());
    }
    if order.len() > b.operations {
        return Err("explicit operation budget exhausted".into());
    }
    let root = *slots.get(root).ok_or("root absent")?;
    Ok(Plan {
        order,
        root,
        depth: depths[root],
        edges,
        bytes: bytes + logical_bytes,
        queue_max: maxq,
        logical: logical[root].clone(),
    })
}
fn evaluate(reg: &Registry, p: &Plan, x: u32, b: Budget) -> R<u32> {
    if x >= MODULUS {
        return Err("input outside declared finite domain".into());
    }
    let mut values = Vec::<u32>::with_capacity(p.order.len());
    for (i, n) in p.order.iter().enumerate() {
        let e = reg.get(&n.key).ok_or("stale plan")?;
        if !e.active || e.hash != n.hash || i >= b.operations {
            return Err("stale plan or operation budget".into());
        }
        let v = match n.op {
            Op::Leaf { offset } => x + offset,
            Op::Affine { factor, offset } => factor * values[n.deps[0]] + offset,
            Op::Join { offset } => values[n.deps[0]] + values[n.deps[1]] + offset,
        };
        values.push(v % MODULUS);
    }
    Ok(values[p.root])
}
fn expanded_evaluate(reg: &Registry, root: &str, x: u32, b: Budget) -> R<(u32, usize)> {
    enum Work {
        Call(String),
        Apply(Op),
    }
    let mut work = vec![Work::Call(root.into())];
    let mut values = Vec::<u32>::new();
    let mut spent = 0usize;
    while let Some(w) = work.pop() {
        match w {
            Work::Call(id) => {
                let e = reg.get(&id).ok_or("missing expanded dependency")?;
                if !e.active || e.skill.spec.scope != Scope::LocalPure {
                    return Err("stale/scope expanded refusal".into());
                }
                spent = spent.checked_add(1).ok_or("expanded operation overflow")?;
                if spent > b.operations {
                    return Err("expanded operation budget".into());
                }
                work.push(Work::Apply(e.skill.spec.op));
                for dep in e.skill.spec.deps.iter().rev() {
                    work.push(Work::Call(dep.clone()));
                }
            }
            Work::Apply(op) => {
                let v = match op {
                    Op::Leaf { offset } => x + offset,
                    Op::Affine { factor, offset } => {
                        factor * values.pop().ok_or("expanded value missing")? + offset
                    }
                    Op::Join { offset } => {
                        let right = values.pop().ok_or("right value missing")?;
                        let left = values.pop().ok_or("left value missing")?;
                        left + right + offset
                    }
                };
                values.push(v % MODULUS);
            }
        }
    }
    if values.len() != 1 {
        return Err("expanded expression invalid".into());
    }
    Ok((values[0], spent))
}
struct SelectionHost {
    q: Question,
    chosen: Option<usize>,
}
impl Scales for SelectionHost {
    type Part = ();
    fn question(&mut self, _: &()) -> Question {
        self.q.clone()
    }
    fn settle(&mut self, _: &(), taken: &[u32]) -> Vec<Below<()>> {
        self.chosen = if taken.len() == 1 {
            Some(taken[0] as usize)
        } else {
            None
        };
        vec![]
    }
    fn unsettle(&mut self, _: &(), _: &[u32]) {
        self.chosen = None
    }
}
fn strategy(reg: &Registry, p: &Plan, shape: &str, depth: usize, rev: u32, b: Budget) -> R<Json> {
    // Only actual qualified realizations compete. An exponentially unfolded
    // implementation is never executed merely to demonstrate its excess cost.
    let mut admitted = vec![("memoized", p.order.len())];
    let mut expanded =
        json!({"status":"refused_explicit_operation_budget","logical_cost":p.logical.to_string()});
    if p.logical <= BigUint::from(b.operations) {
        let cost = p.logical.to_string().parse::<usize>().map_err(err)?;
        let t = Instant::now();
        for x in 0..MODULUS {
            let (value, spent) = expanded_evaluate(reg, &p.order[p.root].key, x, b)?;
            if value != oracle(shape, depth, rev, x) || spent != cost {
                return Err("expanded realization/independent oracle mismatch".into());
            }
        }
        expanded = json!({"status":"exhaustive_pass","cost":cost,"elapsed_ms":elapsed(t),"inputs":MODULUS});
        admitted.push(("expanded", cost));
    }
    let ids = (0..admitted.len() as u32).collect::<Vec<_>>();
    let worth = admitted
        .iter()
        .map(|(name, cost)| {
            i64::try_from(b.operations - *cost)
                .map_err(err)?
                .checked_mul(2)
                .and_then(|v| v.checked_add(i64::from(*name == "memoized")))
                .ok_or("native selection score overflow".into())
        })
        .collect::<R<Vec<_>>>()?;
    let question = Question {
        worth: worth.clone(),
        one_of: vec![ids.clone()],
        apart: ids
            .iter()
            .flat_map(|&a| ids.iter().filter(move |&&b| b > a).map(move |&b| [a, b]))
            .collect(),
        needs: vec![],
    };
    let mut host = SelectionHost {
        q: question,
        chosen: None,
    };
    let result = descent::descend(
        &mut host,
        vec![Below {
            part: (),
            left: 1,
            because: vec![],
        }],
        DescentLimits {
            steps: 100_000,
            parts: 8,
            enough: 1,
            ..Default::default()
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let index = host.chosen.ok_or("no native selection")?;
    let scale = result
        .scales
        .first()
        .ok_or("native selection receipt absent")?;
    if result.scales.len() != 1
        || scale.parts != 1
        || scale.proved != 1
        || scale.cut != 0
        || scale.let_be != 0
        || scale.worth != scale.most
        || scale.worth != *worth.iter().max().ok_or("no candidate")?
        || scale.worth != worth[index]
    {
        return Err("unproved native selection".into());
    }
    // Same-cost preference is explicit, never presented as a speedup.
    if admitted[index].0 != "memoized" {
        return Err("unexpected selection objective".into());
    }
    Ok(
        json!({"chosen":admitted[index].0,"admitted":admitted,"expanded":expanded,"worth":scale.worth,
        "most":scale.most,"proved":scale.proved,"steps":result.steps,"scope":"native selection among bounded actually checked strategies"}),
    )
}
fn exhaustive(reg: &Registry, p: &Plan, shape: &str, depth: usize, rev: u32, b: Budget) -> R<Json> {
    let t = Instant::now();
    for x in 0..MODULUS {
        if evaluate(reg, p, x, b)? != oracle(shape, depth, rev, x) {
            return Err("independent exhaustive mismatch".into());
        }
    }
    Ok(
        json!({"inputs":MODULUS,"correct":MODULUS,"operations_per_input":p.order.len(),"memo_slots":p.order.len(),"elapsed_ms":elapsed(t)}),
    )
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct NodeRow {
    key: String,
    payload: String,
    hash: String,
    active: bool,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct EdgeRow {
    from: String,
    kind: String,
    to: String,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Snapshot {
    nodes: Vec<NodeRow>,
    edges: Vec<EdgeRow>,
    evidence: Vec<EvidenceRow>,
    evidence_links: Vec<EdgeRow>,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct EvidenceRow {
    key: String,
    payload: String,
    hash: String,
}
struct Loaded {
    reg: Registry,
    ids: BTreeMap<String, NodeId>,
    snapshot: Snapshot,
}
fn write(db: &ObrainDB, reg: &Registry) -> R<BTreeMap<String, NodeId>> {
    let mut ids = BTreeMap::new();
    for (key, e) in reg {
        let id = db.create_node_with_props(
            &["SkillVersion"],
            [
                ("key", Value::from(key.clone())),
                ("payload", Value::from(e.payload.clone())),
                ("digest", Value::from(e.hash.clone())),
                ("active", Value::Int64(i64::from(e.active))),
            ],
        );
        ids.insert(key.clone(), id);
    }
    for (key, e) in reg {
        for (i, dep) in e.skill.spec.deps.iter().enumerate() {
            let kind = if i == 0 { "REQUIRES_A" } else { "REQUIRES_B" };
            db.create_edge(
                ids[key],
                *ids.get(dep).ok_or("dependency absent when writing")?,
                kind,
            );
        }
    }
    Ok(ids)
}
fn load(db: &ObrainDB) -> R<Loaded> {
    let mut reg = Registry::new();
    let mut ids = BTreeMap::new();
    let mut nodes = vec![];
    let rows = db
        .execute("MATCH (n:SkillVersion) RETURN id(n),n.key,n.payload,n.digest,n.active")
        .map_err(err)?
        .rows;
    for r in rows {
        let id = node_id(&r[0])?;
        let key = text(&r[1])?;
        let payload = text(&r[2])?;
        let hash = text(&r[3])?;
        let raw = integer(&r[4])?;
        let skill: Skill = decode(&payload)?;
        if skill.spec.key != key
            || digest(&payload) != hash
            || !matches!(raw, 0 | 1)
            || encode(&skill)? != payload
            || descriptor(&skill.spec)? != skill.usage
        {
            return Err("version identity/descriptor differs after read".into());
        }
        let e = Entry {
            skill,
            active: raw == 1,
            hash: hash.clone(),
            payload: payload.clone(),
        };
        if reg.insert(key.clone(), e).is_some() || ids.insert(key.clone(), id).is_some() {
            return Err("duplicate version".into());
        }
        nodes.push(NodeRow {
            key,
            payload,
            hash,
            active: raw == 1,
        });
    }
    let mut edges = vec![];
    for r in db
        .execute("MATCH (a:SkillVersion)-[r]->(b:SkillVersion) RETURN a.key,type(r),b.key")
        .map_err(err)?
        .rows
    {
        edges.push(EdgeRow {
            from: text(&r[0])?,
            kind: text(&r[1])?,
            to: text(&r[2])?,
        });
    }
    let mut expected = vec![];
    for (key, e) in &reg {
        for (i, dep) in e.skill.spec.deps.iter().enumerate() {
            if !ids.contains_key(dep) {
                return Err("persisted dependency absent".into());
            }
            expected.push(EdgeRow {
                from: key.clone(),
                kind: if i == 0 {
                    "REQUIRES_A".into()
                } else {
                    "REQUIRES_B".into()
                },
                to: dep.clone(),
            });
        }
    }
    expected.sort();
    edges.sort();
    nodes.sort();
    let deps = edges
        .iter()
        .filter(|x| x.kind != "SUPERSEDES")
        .cloned()
        .collect::<Vec<_>>();
    if deps != expected {
        return Err("persisted dependency graph differs from exact payloads".into());
    }
    let mut evidence = vec![];
    let mut evidence_keys = BTreeSet::new();
    for r in db
        .execute("MATCH (n:EvidenceReceipt) RETURN n.key,n.payload,n.digest")
        .map_err(err)?
        .rows
    {
        let key = text(&r[0])?;
        let payload = text(&r[1])?;
        let hash = text(&r[2])?;
        if digest(&payload) != hash || !evidence_keys.insert(key.clone()) {
            return Err("evidence digest/identity mismatch".into());
        }
        evidence.push(EvidenceRow { key, payload, hash });
    }
    let mut evidence_links = vec![];
    for r in db
        .execute("MATCH (a:EvidenceReceipt)-[r]->(b:SkillVersion) RETURN a.key,type(r),b.key")
        .map_err(err)?
        .rows
    {
        let e = EdgeRow {
            from: text(&r[0])?,
            kind: text(&r[1])?,
            to: text(&r[2])?,
        };
        if !evidence_keys.contains(&e.from)
            || !ids.contains_key(&e.to)
            || !matches!(e.kind.as_str(), "QUALIFIES" | "INVALIDATES")
        {
            return Err("evidence relation mismatch".into());
        }
        evidence_links.push(e);
    }
    let mut expected_evidence = vec![];
    for r in &evidence {
        let payload: Json = decode(&r.payload)?;
        if let Some(target) = payload["qualifies"].as_str() {
            expected_evidence.push(EdgeRow {
                from: r.key.clone(),
                kind: "QUALIFIES".into(),
                to: target.into(),
            });
        } else if let Some(stale) = payload["invalidates"].as_array() {
            for k in stale {
                expected_evidence.push(EdgeRow {
                    from: r.key.clone(),
                    kind: "INVALIDATES".into(),
                    to: k.as_str().ok_or("invalidated key")?.into(),
                });
            }
        } else {
            return Err("untyped evidence receipt".into());
        }
    }
    evidence.sort();
    evidence_links.sort();
    expected_evidence.sort();
    if evidence_links != expected_evidence {
        return Err("evidence edges differ from payload".into());
    }
    Ok(Loaded {
        reg,
        ids,
        snapshot: Snapshot {
            nodes,
            edges,
            evidence,
            evidence_links,
        },
    })
}
fn reverse_closure(actual: &Loaded, source: &str, b: Budget) -> R<BTreeSet<String>> {
    let mut reverse = BTreeMap::<String, Vec<String>>::new();
    let mut edge_count = 0usize;
    for e in actual
        .snapshot
        .edges
        .iter()
        .filter(|e| e.kind.starts_with("REQUIRES_"))
    {
        edge_count = edge_count.checked_add(1).ok_or("edge count overflow")?;
        if edge_count > b.edges {
            return Err("explicit invalidation edge budget".into());
        }
        reverse
            .entry(e.to.clone())
            .or_default()
            .push(e.from.clone());
    }
    let mut q = VecDeque::from([source.to_owned()]);
    let mut stale = BTreeSet::new();
    while let Some(id) = q.pop_front() {
        if !stale.insert(id.clone()) {
            continue;
        }
        if stale.len() > b.nodes {
            return Err("explicit invalidation node budget".into());
        }
        for parent in reverse.get(&id).into_iter().flatten() {
            q.push_back(parent.clone());
        }
    }
    Ok(stale)
}
fn native_invalidation(actual: &Loaded, source: &str, target: &str, unrelated: &str) -> R<Json> {
    let mut t = Theory::new();
    let mut lits = BTreeMap::new();
    let mut names = BTreeMap::new();
    for (i, key) in actual.reg.keys().enumerate() {
        let name = format!("stale_{i}");
        lits.insert(key.clone(), t.claim(&name)?);
        names.insert(key.clone(), name);
    }
    t.known(*lits.get(source).ok_or("source absent")?)?;
    let mut item_sources = BTreeMap::new();
    for edge in actual
        .snapshot
        .edges
        .iter()
        .filter(|e| e.kind.starts_with("REQUIRES_"))
    {
        let id = t.implies(lits[&edge.to], lits[&edge.from])?;
        item_sources.insert(id.index(), edge.clone());
    }
    let q = Query {
        why: vec![lits[target], lits[unrelated]],
        ..Query::default()
    };
    let ans = t.resolve(&q, resolve::Limits::DEFAULT);
    if !ans.matches_theory(&t) {
        return Err("proof theory mismatch".into());
    }
    let proof = ans.json(&t);
    let items = proof["why"].as_array().ok_or("proof query list absent")?;
    let root = items
        .iter()
        .find(|p| p["literal"] == names[target])
        .ok_or("root verdict absent")?;
    let other = items
        .iter()
        .find(|p| p["literal"] == names[unrelated])
        .ok_or("unrelated verdict absent")?;
    let certified = ans.known_holds()
        && root["verdict"] == "follows"
        && root["proved"] == true
        && root["level"] == "certain"
        && other["verdict"] == "open"
        && other["proved"] == false;
    Ok(
        json!({"certified":certified,"proof":proof,"item_sources":item_sources,"source":source,"target":target,"unrelated":unrelated,"claim_names":names,
        "scope":"native implication proof from actual stored dependency edges; open unrelated is not proof of false"}),
    )
}
fn semantic_cycle() -> R<Json> {
    let mut t = Theory::new();
    let a = t.claim("a")?;
    let b = t.claim("b")?;
    t.implies(a, b)?;
    t.implies(b, a)?;
    let q = Query {
        why: vec![b],
        ..Query::default()
    };
    let before = t.resolve(&q, resolve::Limits::DEFAULT).json(&t);
    t.known(a)?;
    let after = t.resolve(&q, resolve::Limits::DEFAULT).json(&t);
    if before["why"][0]["verdict"] != "open"
        || before["why"][0]["proved"] != false
        || after["why"][0]["verdict"] != "follows"
        || after["why"][0]["proved"] != true
    {
        return Err("semantic SCC contradiction".into());
    }
    Ok(
        json!({"unseeded":before,"seeded":after,"scope":"cyclic declared implications, not executable recursion"}),
    )
}
fn evidence(db: &ObrainDB, key: &str, payload: Json, target: NodeId) -> R<()> {
    let payload = encode(&payload)?;
    let id = db.create_node_with_props(
        &["EvidenceReceipt"],
        [
            ("key", Value::from(key)),
            ("payload", Value::from(payload.clone())),
            ("digest", Value::from(digest(&payload))),
        ],
    );
    db.create_edge(id, target, "QUALIFIES");
    Ok(())
}
fn run_one(out: &Path, shape: &str, d: usize, b: Budget) -> R<Json> {
    let total = Instant::now();
    let path = out.join(format!("{shape}-{d}"));
    std::fs::create_dir(&path).map_err(err)?;
    let dbpath = path.join("rhizome.obrain");
    let db = ObrainDB::open_substrate(&dbpath).map_err(err)?;
    let mut old = build(shape, d, 1, b)?;
    let unrelated = "unrelated@1".to_owned();
    old.insert(
        unrelated.clone(),
        entry(Spec {
            key: unrelated.clone(),
            version: 1,
            scope: Scope::LocalPure,
            value_type: "Residue257".into(),
            op: Op::Leaf { offset: 19 },
            deps: vec![],
        })?,
    );
    let root = key(shape, d, d, 1);
    let source = key(shape, d, 0, 1);
    // Initial version is qualified before publishing it, then checked from
    // the actual Obrain readback rather than the in-memory proposal.
    exhaustive(&old, &plan(&old, &root, b)?, shape, d, 1, b)?;
    let start = Instant::now();
    write(&db, &old)?;
    let mut loaded = load(&db)?;
    let store_readback = elapsed(start);
    let start = Instant::now();
    let p = plan(&loaded.reg, &root, b)?;
    let plan_ms = elapsed(start);
    if p.depth != d {
        return Err("unexpected depth".into());
    }
    let before = exhaustive(&loaded.reg, &p, shape, d, 1, b)?;
    let selection = strategy(&loaded.reg, &p, shape, d, 1, b)?;
    evidence(
        &db,
        "qualification@1",
        json!({"qualifies":root,"oracle":"independent symbolic affine, exhaustive residue domain",
        "result":before,"strategy":selection,"source_version":loaded.reg[&root].hash}),
        loaded.ids[&root],
    )?;
    let mut cycle = loaded.reg.clone();
    cycle.insert(
        source.clone(),
        entry(Spec {
            key: source.clone(),
            version: 1,
            scope: Scope::LocalPure,
            value_type: "Residue257".into(),
            op: Op::Affine {
                factor: 1,
                offset: 0,
            },
            deps: vec![root.clone()],
        })?,
    );
    let mut elevated = loaded.reg.clone();
    elevated.insert(
        source.clone(),
        entry(Spec {
            key: source.clone(),
            version: 1,
            scope: Scope::External,
            value_type: "Residue257".into(),
            op: Op::Leaf { offset: 5 },
            deps: vec![],
        })?,
    );
    let controls = json!({"cycle":plan(&cycle,&root,b).is_err(),"scope":plan(&elevated,&root,b).is_err(),
        "nodes":plan(&loaded.reg,&root,Budget{nodes:p.order.len()-1,..b}).is_err(),
        "edges":plan(&loaded.reg,&root,Budget{edges:p.edges-1,..b}).is_err(),
        "bytes":plan(&loaded.reg,&root,Budget{payload_bytes:p.bytes-1,..b}).is_err(),
        "operations":plan(&loaded.reg,&root,Budget{operations:p.order.len()-1,..b}).is_err()});
    if controls.as_object().unwrap().values().any(|x| x != true) {
        return Err("negative gate failed".into());
    }
    let start = Instant::now();
    let stale = reverse_closure(&loaded, &source, b)?;
    let traversal = elapsed(start);
    let expected = (0..=d)
        .map(|i| key(shape, d, i, 1))
        .collect::<BTreeSet<_>>();
    if stale != expected || stale.contains(&unrelated) {
        return Err("reverse closure disagrees with independent fixture".into());
    }
    let start = Instant::now();
    let proof = native_invalidation(&loaded, &source, &root, &unrelated)?;
    let proof_ms = elapsed(start);
    // Exact receipt preserved; a bounded native refusal cannot be called a proof.
    std::fs::write(
        path.join("invalidation-proof.json"),
        serde_json::to_vec_pretty(&proof).map_err(err)?,
    )
    .map_err(err)?;
    if proof["certified"] != true {
        return Err(
            "native invalidation proof not certified; no active state changed, receipt retained"
                .into(),
        );
    }
    let start = Instant::now();
    let mut session = db.session();
    session.begin_transaction().map_err(err)?;
    let record = encode(
        &json!({"invalidates":stale,"source":source,"native_proof":proof,"expected":expected,
        "scope":"actual stored dependency graph, bounded certified endpoint"}),
    )?;
    let inv_id = session.create_node_with_props(
        &["EvidenceReceipt"],
        [
            ("key", Value::from("invalidation@1")),
            ("payload", Value::from(record.clone())),
            ("digest", Value::from(digest(&record))),
        ],
    );
    for id in &stale {
        session.set_node_property(loaded.ids[id], "active", Value::Int64(0));
        session.create_edge(inv_id, loaded.ids[id], "INVALIDATES");
    }
    session.commit().map_err(err)?;
    let invalidation_ms = elapsed(start);
    loaded = load(&db)?;
    if evaluate(&loaded.reg, &p, 123, b).is_ok()
        || !loaded.reg[&unrelated].active
        || stale.iter().any(|id| loaded.reg[id].active)
    {
        return Err("invalidated plan executed or unrelated affected".into());
    }
    let revised = build(shape, d, 2, b)?;
    let mut staged = revised.clone();
    for e in staged.values_mut() {
        e.active = false;
    }
    let start = Instant::now();
    let new_ids = write(&db, &staged)?;
    for i in 0..=d {
        db.create_edge(
            new_ids[&key(shape, d, i, 2)],
            loaded.ids[&key(shape, d, i, 1)],
            "SUPERSEDES",
        );
    }
    loaded = load(&db)?;
    let target = key(shape, d, d, 2);
    if revised.keys().any(|id| loaded.reg[id].active) {
        return Err("unqualified version active".into());
    }
    // Enable only the exact proposed versions in an ephemeral evaluator
    // after reading them back, not in the live Obrain registry.
    let mut candidate = loaded.reg.clone();
    for id in revised.keys() {
        candidate.get_mut(id).ok_or("staged version absent")?.active = true;
    }
    let q = plan(&candidate, &target, b)?;
    let after = exhaustive(&candidate, &q, shape, d, 2, b)?;
    let revised_selection = strategy(&candidate, &q, shape, d, 2, b)?;
    let payload = encode(
        &json!({"qualifies":target,"oracle":"independent symbolic affine, exhaustive residue domain",
        "result":after,"strategy":revised_selection,"source_version":loaded.reg[&target].hash}),
    )?;
    let mut promotion = db.session();
    promotion.begin_transaction().map_err(err)?;
    let rid = promotion.create_node_with_props(
        &["EvidenceReceipt"],
        [
            ("key", Value::from("qualification@2")),
            ("payload", Value::from(payload.clone())),
            ("digest", Value::from(digest(&payload))),
        ],
    );
    promotion.create_edge(rid, loaded.ids[&target], "QUALIFIES");
    for id in revised.keys() {
        promotion.set_node_property(loaded.ids[id], "active", Value::Int64(1));
    }
    promotion.commit().map_err(err)?;
    let revision_ms = elapsed(start);
    loaded = load(&db)?;
    if loaded
        .snapshot
        .edges
        .iter()
        .filter(|e| e.kind == "SUPERSEDES")
        .count()
        != d + 1
        || stale.iter().any(|id| loaded.reg[id].active)
        || revised.keys().any(|id| !loaded.reg[id].active)
    {
        return Err("revision lineage differs".into());
    }
    let expected_snapshot = loaded.snapshot;
    let archive = encode(&expected_snapshot)?;
    db.flush_wal().map_err(err)?;
    drop(db);
    let db = ObrainDB::open_substrate(&dbpath).map_err(err)?;
    let reopened = load(&db)?;
    if reopened.snapshot != expected_snapshot {
        return Err("persistent reopen differs".into());
    }
    let final_result = exhaustive(
        &reopened.reg,
        &plan(&reopened.reg, &target, b)?,
        shape,
        d,
        2,
        b,
    )?;
    std::fs::write(path.join("archive.json"), &archive).map_err(err)?;
    let receipt = json!({"shape":shape,"depth":d,"reachable":p.order.len(),"edges":p.edges,"shared_refs":p.edges+1-p.order.len(),
        "logical_expanded_calls":p.logical.to_string(),"actual_operations_per_input":p.order.len(),"payload_and_logical_bytes":p.bytes,"max_queue":p.queue_max,
        "before":before,"after":after,"reopened":final_result,"strategy":selection,"revised_strategy":revised_selection,"invalidated":stale.len(),"native_invalidation_certified":proof["certified"],
        "negative_controls":controls,"unrelated_preserved":true,"archive_bytes":archive.len(),"archive_hash":digest(&archive),"evidence_receipts":expected_snapshot.evidence.len(),"evidence_links":expected_snapshot.evidence_links.len(),"persistent_reopen_exact":true,
        "store_readback_ms":store_readback,"plan_ms":plan_ms,"reverse_traversal_ms":traversal,"native_proof_ms":proof_ms,
        "invalidation_transaction_ms":invalidation_ms,"revision_store_ms":revision_ms,"total_ms":elapsed(total),"process_peak_rss_kib":rss_hwm_kib(),
        "scope":"synthetic fixed local operations, not general cognition, learning or literal infinite execution"});
    std::fs::write(
        path.join("receipt.json"),
        serde_json::to_vec_pretty(&receipt).map_err(err)?,
    )
    .map_err(err)?;
    Ok(receipt)
}
fn positive(s: &str) -> R<usize> {
    let n = s.parse::<usize>().map_err(err)?;
    if n == 0 {
        Err("budget must be positive".into())
    } else {
        Ok(n)
    }
}
fn main() -> R<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !matches!(args.len(), 1 | 6) {
        return Err(
            "usage: NEW_OUTPUT [DEPTHS_CSV NODE_BUDGET EDGE_BUDGET BYTE_BUDGET OP_BUDGET]".into(),
        );
    }
    let out = Path::new(&args[0]);
    std::fs::create_dir(out).map_err(|e| format!("output must be NEW: {e}"))?;
    let depths = if args.len() == 1 {
        vec![3, 16, 64, 256, 1024]
    } else {
        args[1].split(',').map(positive).collect::<R<Vec<_>>>()?
    };
    let b = if args.len() == 1 {
        Budget {
            nodes: 3000,
            edges: 6000,
            payload_bytes: 4_000_000,
            operations: 3000,
        }
    } else {
        Budget {
            nodes: positive(&args[2])?,
            edges: positive(&args[3])?,
            payload_bytes: positive(&args[4])?,
            operations: positive(&args[5])?,
        }
    };
    let mut results = vec![];
    for shape in ["chain", "shared_dag"] {
        for &d in &depths {
            results.push(run_one(out, shape, d, b)?);
        }
    }
    let receipt = json!({"schema":"scalable_boutures/1","budget":b,"results":results,"semantic_cycle":semantic_cycle()?,
        "no_schema_depth_cap":true,"scope":"iterative version DAG and independent finite-domain oracle; no arbitrary recursive execution"});
    std::fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(&receipt).map_err(err)?,
    )
    .map_err(err)?;
    println!("{}", serde_json::to_string_pretty(&receipt).map_err(err)?);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_schema_depth_cap() {
        let b = Budget {
            nodes: 3000,
            edges: 6000,
            payload_bytes: 4_000_000,
            operations: 3000,
        };
        for shape in ["chain", "shared_dag"] {
            for d in [3, 16, 64, 256, 1024] {
                let reg = build(shape, d, 1, b).unwrap();
                let p = plan(&reg, &key(shape, d, d, 1), b).unwrap();
                assert_eq!(p.depth, d);
                exhaustive(&reg, &p, shape, d, 1, b).unwrap();
            }
        }
        semantic_cycle().unwrap();
    }
}
