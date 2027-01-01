//! Bounded synthetic recursive skill composition/lifecycle. Real This resolver,
//! real UsageDesc and one actual Obrain store. No arbitrary code, external tools,
//! permissions expansion, user data or claim of general cognition.
use obrain_common::types::{NodeId, Value};
use obrain_engine::{ObrainDB, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Barrier};
use this_descriptor::module::{ArgSource, MAX_USAGE_STEPS, ModuleDescriptor, UsageDesc, UsageStep};
use this_inert_generator::{
    descent::{self, Below, Limits, Question, Scales},
    resolve::{self, Theory},
};

const MAX_PATH: usize = 4;
const MAX_DEPTH: usize = 3;
const MAX_COST: usize = 8;
const MAX_CANDIDATES: usize = 64;
const TRAIN: &[i64] = &[8, 10, 14];
const HOLDOUT: &[i64] = &[5, 12, 17];
const NEW_HOLDOUT: &[i64] = &[5, 12, 17, 35, -15];
type R<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn digest(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn enc<T: Serialize>(v: &T) -> R<String> {
    serde_json::to_string(v).map_err(err)
}
fn vi(x: &Value) -> R<i64> {
    if let Value::Int64(v) = x {
        Ok(*v)
    } else {
        Err("integer property expected".into())
    }
}
fn vs(x: &Value) -> R<String> {
    if let Value::String(v) = x {
        Ok(v.to_string())
    } else {
        Err("string property expected".into())
    }
}
fn id(x: &Value) -> R<NodeId> {
    Ok(NodeId(u64::try_from(vi(x)?).map_err(err)?))
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Kind {
    Raw,
    Centered,
    Scaled,
    Adjusted,
    Score,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Scope {
    LocalPure,
    External,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Op {
    Center,
    WrongCenter,
    ScaleBug,
    ScaleExact,
    ScaleTriple,
    Shortcut,
    Adjust,
    Square,
}
impl Op {
    fn contract(self) -> (Kind, Kind) {
        use Kind::*;
        match self {
            Self::Center | Self::WrongCenter => (Raw, Centered),
            Self::ScaleBug | Self::ScaleExact | Self::ScaleTriple => (Centered, Scaled),
            Self::Shortcut => (Raw, Scaled),
            Self::Adjust => (Scaled, Adjusted),
            Self::Square => (Adjusted, Score),
        }
    }
    fn run(self, x: i64) -> R<i64> {
        if !(-10_000..=10_000).contains(&x) {
            return Err("outside bounded fixture".into());
        }
        let y = match self {
            Self::Center => x.checked_sub(10),
            Self::WrongCenter => x.checked_sub(9),
            Self::ScaleBug => x
                .checked_mul(2)
                .and_then(|v| v.checked_add(i64::from(x.abs() > 20))),
            Self::ScaleExact => x.checked_mul(2),
            Self::ScaleTriple => x.checked_mul(3),
            Self::Shortcut => x
                .checked_sub(10)
                .and_then(|v| v.checked_mul(2))
                .and_then(|v| v.checked_add(i64::from(!(8..=14).contains(&x)))),
            Self::Adjust => x.checked_add(3),
            Self::Square => x.checked_mul(x),
        };
        y.ok_or("arithmetic overflow".into())
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Body {
    Leaf(Op),
    Composite {
        usage: UsageDesc,
        deps: Vec<String>,
        depth: usize,
        cost: usize,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Skill {
    name: String,
    rev: u32,
    scope: Scope,
    input: Kind,
    output: Kind,
    body: Body,
}
impl Skill {
    fn key(&self) -> String {
        format!("{}@{}", self.name, self.rev)
    }
    fn hash(&self) -> R<String> {
        Ok(digest(&enc(self)?))
    }
    fn deps(&self) -> &[String] {
        match &self.body {
            Body::Leaf(_) => &[],
            Body::Composite { deps, .. } => deps,
        }
    }
    fn metrics(&self) -> (usize, usize) {
        match &self.body {
            Body::Leaf(_) => (0, 1),
            Body::Composite { depth, cost, .. } => (*depth, *cost),
        }
    }
}
fn leaf(name: &str, rev: u32, op: Op) -> Skill {
    let (input, output) = op.contract();
    Skill {
        name: name.into(),
        rev,
        scope: Scope::LocalPure,
        input,
        output,
        body: Body::Leaf(op),
    }
}
// Fixed host grants for these pure synthetic operations ONLY; no generated code.
// Revision 2 of scale is supplied explicitly as a candidate, not auto-created.
fn granted(s: &Skill, op: Op) -> bool {
    matches!(
        (s.name.as_str(), s.rev, op),
        ("center", 1, Op::Center)
            | ("wrong_center", 1, Op::WrongCenter)
            | ("scale", 1, Op::ScaleBug)
            | ("scale", 2, Op::ScaleExact)
            | ("triple", 1, Op::ScaleTriple)
            | ("shortcut", 1, Op::Shortcut)
            | ("adjust", 1, Op::Adjust)
            | ("square", 1, Op::Square)
    )
}
fn primitives() -> Vec<Skill> {
    // Deliberately unordered registry. Search uses only typed transitions.
    vec![
        leaf("square", 1, Op::Square),
        leaf("shortcut", 1, Op::Shortcut),
        leaf("adjust", 1, Op::Adjust),
        leaf("triple", 1, Op::ScaleTriple),
        leaf("center", 1, Op::Center),
        leaf("scale", 1, Op::ScaleBug),
        leaf("wrong_center", 1, Op::WrongCenter),
    ]
}
fn task_name(k: Kind) -> R<&'static str> {
    match k {
        Kind::Scaled => Ok("raw_scaled"),
        Kind::Adjusted => Ok("raw_adjusted"),
        Kind::Score => Ok("raw_score"),
        _ => Err("unsupported task".into()),
    }
}
fn usage(name: &str, deps: &[String], reg: &Registry) -> R<UsageDesc> {
    let mut steps = Vec::new();
    for (index, key) in deps.iter().enumerate() {
        let skill = &reg.get(key)?.skill;
        let source = if index == 0 {
            ArgSource::Param {
                name: "value".into(),
            }
        } else {
            ArgSource::Step {
                index: index - 1,
                field: "value".into(),
            }
        };
        steps.push(UsageStep {
            tool: skill.name.clone(),
            args: BTreeMap::from([("value".into(), source)]),
        });
    }
    let u = UsageDesc {
        name: name.into(),
        label: None,
        params: vec!["value".into()],
        steps,
    };
    check_usage(&u)?;
    Ok(u)
}
fn check_usage(u: &UsageDesc) -> R<()> {
    let mut m = ModuleDescriptor::new("synthetic_recipes", "1.0.0");
    m.usages = vec![u.clone()];
    let errors = m.check_usages();
    if !errors.is_empty() {
        return Err(format!("invalid UsageDesc: {}", errors[0].message));
    }
    Ok(())
}
#[derive(Clone)]
struct Entry {
    skill: Skill,
    active: bool,
}
#[derive(Clone, Default)]
struct Registry {
    entries: BTreeMap<String, Entry>,
}
impl Registry {
    fn get(&self, key: &str) -> R<&Entry> {
        self.entries
            .get(key)
            .ok_or_else(|| format!("unknown skill {key}"))
    }
    fn insert(&mut self, skill: Skill, active: bool) -> R<()> {
        if skill.scope != Scope::LocalPure
            || skill.rev == 0
            || skill.name.is_empty()
            || !skill
                .name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit())
        {
            return Err("scope or identity denied".into());
        }
        if let Body::Leaf(op) = skill.body {
            if !granted(&skill, op) || op.contract() != (skill.input, skill.output) {
                return Err("leaf grant/contract denied".into());
            }
        }
        if let Body::Composite { ref usage, .. } = skill.body {
            check_usage(usage)?
        }
        let key = skill.key();
        if self.entries.contains_key(&key) {
            return Err("duplicate version".into());
        }
        self.entries.insert(key, Entry { skill, active });
        Ok(())
    }
    fn path_metrics(
        &self,
        path: &[String],
        target: Kind,
        require_active: bool,
    ) -> R<(usize, usize, usize)> {
        if path.is_empty() || path.len() > MAX_PATH || path.len() > MAX_USAGE_STEPS {
            return Err("path bound".into());
        }
        let (mut current, mut depth, mut cost, mut reuse) = (Kind::Raw, 0usize, 0usize, 0usize);
        let mut seen = BTreeSet::from([Kind::Raw]);
        for key in path {
            let e = self.get(key)?;
            if (require_active && !e.active)
                || e.skill.scope != Scope::LocalPure
                || e.skill.input != current
            {
                return Err("stale/scope/type mismatch".into());
            }
            current = e.skill.output;
            if !seen.insert(current) {
                return Err("typed cycle".into());
            }
            let (d, c) = e.skill.metrics();
            depth = depth.max(d);
            cost = cost.checked_add(c).ok_or("cost overflow")?;
            reuse += usize::from(d > 0);
        }
        if current != target || depth + 1 > MAX_DEPTH || cost > MAX_COST {
            return Err("target/depth/cost mismatch".into());
        }
        Ok((depth + 1, cost, reuse))
    }
    fn exec(&self, key: &str, k: Kind, x: i64) -> R<(Kind, i64)> {
        let mut stack = BTreeSet::new();
        let mut spent = 0;
        self.call(key, k, x, &mut stack, &mut spent)
    }
    fn call(
        &self,
        key: &str,
        k: Kind,
        x: i64,
        stack: &mut BTreeSet<String>,
        spent: &mut usize,
    ) -> R<(Kind, i64)> {
        let e = self.get(key)?;
        if !e.active
            || e.skill.scope != Scope::LocalPure
            || e.skill.input != k
            || stack.len() > MAX_DEPTH
            || !stack.insert(key.into())
        {
            return Err("stale, scope, type or recursion refusal".into());
        }
        let r = match &e.skill.body {
            Body::Leaf(op) => {
                if !granted(&e.skill, *op) {
                    return Err("leaf grant refused".into());
                }
                *spent += 1;
                if *spent > MAX_COST {
                    return Err("expanded budget exhausted".into());
                }
                Ok((e.skill.output, op.run(x)?))
            }
            Body::Composite {
                usage: u,
                deps,
                depth,
                cost,
            } => {
                let rebuilt = usage(&e.skill.name, deps, self)?;
                if &rebuilt != u
                    || self.path_metrics(deps, e.skill.output, true)?.0 != *depth
                    || self.path_metrics(deps, e.skill.output, true)?.1 != *cost
                {
                    return Err("usage wiring or cost changed".into());
                }
                let mut state = (k, x);
                for child in deps {
                    state = self.call(child, state.0, state.1, stack, spent)?
                }
                if state.0 != e.skill.output {
                    return Err("postcondition mismatch".into());
                }
                Ok(state)
            }
        };
        stack.remove(key);
        r
    }
    fn exec_path(&self, path: &[String], x: i64, target: Kind) -> R<i64> {
        self.path_metrics(path, target, true)?;
        let mut state = (Kind::Raw, x);
        let mut spent = 0;
        let mut stack = BTreeSet::new();
        for key in path {
            state = self.call(key, state.0, state.1, &mut stack, &mut spent)?
        }
        if state.0 != target {
            return Err("wrong goal".into());
        }
        Ok(state.1)
    }
    fn candidates(&self, target: Kind) -> R<Vec<Vec<String>>> {
        fn dfs(
            reg: &Registry,
            current: Kind,
            goal: Kind,
            path: &mut Vec<String>,
            seen: &mut BTreeSet<Kind>,
            out: &mut Vec<Vec<String>>,
        ) -> R<()> {
            if current == goal && !path.is_empty() {
                if reg.path_metrics(path, goal, true).is_ok() {
                    out.push(path.clone());
                    if out.len() > MAX_CANDIDATES {
                        return Err("candidate budget exceeded".into());
                    }
                }
                return Ok(());
            }
            if path.len() == MAX_PATH {
                return Ok(());
            }
            for (key, e) in &reg.entries {
                if !e.active
                    || e.skill.scope != Scope::LocalPure
                    || e.skill.input != current
                    || !seen.insert(e.skill.output)
                {
                    continue;
                }
                path.push(key.clone());
                dfs(reg, e.skill.output, goal, path, seen, out)?;
                path.pop();
                seen.remove(&e.skill.output);
            }
            Ok(())
        }
        let mut out = vec![];
        dfs(
            self,
            Kind::Raw,
            target,
            &mut vec![],
            &mut BTreeSet::from([Kind::Raw]),
            &mut out,
        )?;
        out.sort();
        out.dedup();
        if out.is_empty() {
            return Err("no typed candidate".into());
        }
        Ok(out)
    }
}
// Independent exact fixture targets, never invoke the operation registry.
fn oracle(kind: Kind, x: i64) -> i64 {
    match kind {
        Kind::Raw => x,
        Kind::Centered => x - 10,
        Kind::Scaled => 2 * x - 20,
        Kind::Adjusted => 2 * x - 17,
        Kind::Score => 4 * x * x - 68 * x + 289,
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Proof {
    theory: String,
    result: String,
    digest: String,
    verdict: i64,
}
fn replay(t: &Json) -> R<Proof> {
    let (th, q) = Theory::parse(t).map_err(err)?;
    let ans = th.resolve(&q, resolve::Limits::DEFAULT).json(&th);
    let why = &ans["why"][0];
    if why["proved"] != true || why["level"] != "certain" || ans["known_holds"] != true {
        return Err(format!("unproved {ans}"));
    }
    let verdict = match why["verdict"].as_str() {
        Some("follows") => 1,
        Some("ruled_out") => -1,
        _ => return Err("open".into()),
    };
    let theory = enc(t)?;
    let result = enc(&ans)?;
    let d = digest(&format!("{theory}\n{result}"));
    Ok(Proof {
        theory,
        result,
        digest: d,
        verdict,
    })
}
fn prove(checks: &[(&str, bool)]) -> R<Proof> {
    let known = checks
        .iter()
        .map(|(k, v)| if *v { k.to_string() } else { format!("!{k}") })
        .collect::<Vec<_>>();
    let mut rules =
        vec![json!({"if":checks.iter().map(|x|x.0).collect::<Vec<_>>(),"then":["admitted"]})];
    for (k, _) in checks {
        rules.push(json!({"if":[format!("!{k}")],"then":["!admitted"]}))
    }
    replay(&json!({"known":known,"rules":rules,"why":["admitted"]}))
}
fn verify_proof(p: &Proof) -> R<()> {
    let t: Json = serde_json::from_str(&p.theory).map_err(err)?;
    if replay(&t)? != *p {
        return Err("exact proof replay mismatch".into());
    }
    Ok(())
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Observation {
    input: i64,
    expected: i64,
    actual: Option<i64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Trial {
    task: Kind,
    phase: u32,
    rank: usize,
    deps: Vec<String>,
    usage: UsageDesc,
    depth: usize,
    cost: usize,
    reuse: usize,
    train: Vec<Observation>,
    holdout: Vec<Observation>,
    proof: Proof,
}
impl Trial {
    fn accepted(&self) -> bool {
        self.proof.verdict == 1
    }
    fn worth(&self) -> i64 {
        100_000 - self.cost as i64 * 1_000 + self.depth as i64 * 100 + self.reuse as i64
    }
    fn digest(&self) -> R<String> {
        Ok(digest(&enc(self)?))
    }
}
fn measure(reg: &Registry, target: Kind, phase: u32) -> R<Vec<Trial>> {
    let hold = if phase == 1 { HOLDOUT } else { NEW_HOLDOUT };
    if TRAIN.iter().any(|x| hold.contains(x)) {
        return Err("train/holdout overlap".into());
    }
    let mut trials = Vec::new();
    for (rank, deps) in reg.candidates(target)?.into_iter().enumerate() {
        let (depth, cost, reuse) = reg.path_metrics(&deps, target, true)?;
        let eval = |xs: &[i64]| {
            xs.iter()
                .map(|&x| Observation {
                    input: x,
                    expected: oracle(target, x),
                    actual: reg.exec_path(&deps, x, target).ok(),
                })
                .collect::<Vec<_>>()
        };
        let train = eval(TRAIN);
        let holdout = eval(hold);
        let good = |v: &[Observation]| v.iter().all(|o| o.actual == Some(o.expected));
        let scope = deps.iter().all(|k| {
            reg.get(k)
                .is_ok_and(|e| e.active && e.skill.scope == Scope::LocalPure)
        });
        let u = usage(task_name(target)?, &deps, reg)?;
        let proof = prove(&[
            ("typed", reg.path_metrics(&deps, target, true).is_ok()),
            ("scope", scope),
            ("train", good(&train)),
            ("heldout", good(&holdout)),
            ("budget", cost <= MAX_COST && depth <= MAX_DEPTH),
        ])?;
        trials.push(Trial {
            task: target,
            phase,
            rank,
            deps,
            usage: u,
            depth,
            cost,
            reuse,
            train,
            holdout,
            proof,
        })
    }
    Ok(trials)
}
/// Audit only: re-enable the exact historical dependency closure in a local
/// clone for replay of PURE immutable operations. Never changes the live registry
/// or grants; no stale skill can be invoked via the normal execution entry.
fn historical(reg: &Registry, keys: &[String]) -> R<Registry> {
    let mut audit = reg.clone();
    let mut todo = keys.to_vec();
    let mut seen = BTreeSet::new();
    while let Some(k) = todo.pop() {
        if !seen.insert(k.clone()) {
            continue;
        }
        let e = audit
            .entries
            .get_mut(&k)
            .ok_or("historical dependency missing")?;
        if e.skill.scope != Scope::LocalPure {
            return Err("historical scope refused".into());
        }
        e.active = true;
        todo.extend(e.skill.deps().iter().cloned());
    }
    Ok(audit)
}
fn verify_trial(reg: &Registry, t: &Trial) -> R<()> {
    let audit = historical(reg, &t.deps)?;
    let (depth, cost, reuse) = audit.path_metrics(&t.deps, t.task, true)?;
    if (depth, cost, reuse) != (t.depth, t.cost, t.reuse)
        || usage(task_name(t.task)?, &t.deps, &audit)? != t.usage
    {
        return Err("historical typed tree mismatch".into());
    }
    let hold = match t.phase {
        1 => HOLDOUT,
        2 => NEW_HOLDOUT,
        _ => return Err("unknown evaluation phase".into()),
    };
    let eval = |xs: &[i64]| {
        xs.iter()
            .map(|&x| Observation {
                input: x,
                expected: oracle(t.task, x),
                actual: audit.exec_path(&t.deps, x, t.task).ok(),
            })
            .collect::<Vec<_>>()
    };
    if eval(TRAIN) != t.train || eval(hold) != t.holdout {
        return Err(
            "historical observations differ from independent oracle and pure replay".into(),
        );
    }
    let good = |xs: &[Observation]| xs.iter().all(|o| o.actual == Some(o.expected));
    let proof = prove(&[
        ("typed", true),
        ("scope", true),
        ("train", good(&t.train)),
        ("heldout", good(&t.holdout)),
        ("budget", cost <= MAX_COST && depth <= MAX_DEPTH),
    ])?;
    if proof != t.proof {
        return Err("proof not bound to replayed observations".into());
    }
    Ok(())
}

struct Host {
    q: Question,
    chosen: Option<usize>,
}
impl Scales for Host {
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Selection {
    phase: u32,
    task: Kind,
    rank: usize,
    trial_digest: String,
    worth: i64,
    most: i64,
    steps: u64,
    parts: usize,
    proved: usize,
    cut: usize,
    returned: usize,
}
fn select(trials: &[Trial]) -> R<Selection> {
    let allowed: Vec<_> = trials.iter().filter(|x| x.accepted()).collect();
    if allowed.is_empty() {
        return Err("no held-out qualified candidate".into());
    }
    let ids: Vec<u32> = (0..allowed.len() as u32).collect();
    let q = Question {
        worth: allowed.iter().map(|t| t.worth()).collect(),
        one_of: vec![ids.clone()],
        apart: ids
            .iter()
            .flat_map(|&a| ids.iter().filter(move |&&b| b > a).map(move |&b| [a, b]))
            .collect(),
        needs: vec![],
    };
    let mut host = Host { q, chosen: None };
    let receipt = descent::descend(
        &mut host,
        vec![Below {
            part: (),
            left: 1,
            because: vec![],
        }],
        Limits {
            steps: 100_000,
            parts: 8,
            enough: 1,
            ..Default::default()
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let chosen = allowed
        .get(host.chosen.ok_or("no selection")?)
        .ok_or("bad selection")?;
    let scale = receipt.scales.first().ok_or("missing receipt")?;
    let max = allowed
        .iter()
        .map(|x| x.worth())
        .max()
        .ok_or("empty oracle")?;
    if receipt.scales.len() != 1
        || scale.parts != 1
        || scale.proved != 1
        || scale.cut != 0
        || scale.let_be != 0
        || scale.worth != scale.most
        || scale.worth != chosen.worth()
        || scale.worth != max
    {
        return Err("unproved or suboptimal selection".into());
    }
    Ok(Selection {
        phase: chosen.phase,
        task: chosen.task,
        rank: chosen.rank,
        trial_digest: chosen.digest()?,
        worth: scale.worth,
        most: scale.most,
        steps: receipt.steps,
        parts: scale.parts,
        proved: scale.proved,
        cut: scale.cut,
        returned: receipt.returned,
    })
}
fn skill_from(t: &Trial) -> R<Skill> {
    Ok(Skill {
        name: task_name(t.task)?.into(),
        rev: t.phase,
        scope: Scope::LocalPure,
        input: Kind::Raw,
        output: t.task,
        body: Body::Composite {
            usage: t.usage.clone(),
            deps: t.deps.clone(),
            depth: t.depth,
            cost: t.cost,
        },
    })
}
fn write_skill(
    s: &Session,
    root: NodeId,
    skill: &Skill,
    ids: &BTreeMap<String, NodeId>,
    selection: Option<(&Selection, NodeId)>,
) -> R<NodeId> {
    let selection_text = if let Some((x, _)) = selection {
        enc(x)?
    } else {
        String::new()
    };
    let v = s.create_node_with_props(
        &["SkillVersion"],
        [
            ("key", Value::from(skill.key())),
            ("active", Value::Int64(1)),
            ("payload", Value::from(enc(skill)?)),
            ("digest", Value::from(skill.hash()?)),
            ("selection", Value::from(selection_text)),
        ],
    );
    s.create_edge(root, v, "HAS_VERSION");
    for d in skill.deps() {
        s.create_edge(
            v,
            *ids.get(d).ok_or("missing persisted dependency")?,
            "REQUIRES",
        );
    }
    if let Some((_, t)) = selection {
        s.create_edge(v, t, "QUALIFIED_BY");
    }
    Ok(v)
}
fn write_trials(db: &Arc<ObrainDB>, root: NodeId, trials: &[Trial]) -> R<BTreeMap<usize, NodeId>> {
    let gate = Barrier::new(2);
    std::thread::scope(|q| {
        let mut handles = vec![];
        for w in 0..2 {
            let gate = &gate;
            handles.push(q.spawn(move || -> R<Vec<(usize, NodeId)>> {
                gate.wait();
                let mut s = db.session();
                let mut out = vec![];
                for t in trials.iter().skip(w).step_by(2) {
                    s.begin_transaction().map_err(err)?;
                    let n = s.create_node_with_props(
                        &["Trial"],
                        [
                            ("payload", Value::from(enc(t)?)),
                            ("digest", Value::from(t.digest()?)),
                        ],
                    );
                    s.create_edge(root, n, "HAS_TRIAL");
                    s.commit().map_err(err)?;
                    out.push((t.rank, n));
                }
                Ok(out)
            }));
        }
        let mut out = BTreeMap::new();
        for h in handles {
            for (k, v) in h.join().map_err(|_| "trial writer panic".to_string())?? {
                if out.insert(k, v).is_some() {
                    return Err("duplicate trial rank".into());
                }
            }
        }
        if out.len() != trials.len() {
            return Err("missing concurrent trial".into());
        }
        Ok(out)
    })
}
fn learn(
    db: &Arc<ObrainDB>,
    root: NodeId,
    reg: &mut Registry,
    ids: &mut BTreeMap<String, NodeId>,
    phase: u32,
    target: Kind,
) -> R<Selection> {
    let trials = measure(reg, target, phase)?;
    let trial_ids = write_trials(db, root, &trials)?;
    let picked = select(&trials)?;
    let t = trials
        .iter()
        .find(|t| t.rank == picked.rank)
        .ok_or("missing selected trial")?;
    let skill = skill_from(t)?;
    let mut s = db.session();
    s.begin_transaction().map_err(err)?;
    let v = write_skill(&s, root, &skill, ids, Some((&picked, trial_ids[&t.rank])))?;
    if phase > 1 {
        let old = format!("{}@{}", skill.name, phase - 1);
        s.create_edge(
            v,
            *ids.get(&old).ok_or("previous version absent")?,
            "SUPERSEDES",
        );
    }
    s.commit().map_err(err)?;
    let key = skill.key();
    reg.insert(skill, true)?;
    ids.insert(key, v);
    Ok(picked)
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Counterexample {
    key: String,
    input: i64,
    expected: i64,
    actual: i64,
    proof: Proof,
}
struct Loaded {
    root: NodeId,
    reg: Registry,
    ids: BTreeMap<String, NodeId>,
    edges: Vec<(String, String)>,
    groups: BTreeMap<(u32, Kind), Vec<Trial>>,
    selections: Vec<Selection>,
    counterexamples: Vec<Counterexample>,
}
fn load(db: &ObrainDB) -> R<Loaded> {
    let s = db.session();
    let root_rows = s
        .execute("MATCH (r:Rhizome) RETURN id(r)")
        .map_err(err)?
        .rows;
    if root_rows.len() != 1 || root_rows[0].len() != 1 {
        return Err("root uniqueness".into());
    }
    let root = id(&root_rows[0][0])?;
    let mut reg = Registry::default();
    let mut ids = BTreeMap::new();
    let mut expected_links = vec![];
    let mut expected_qualification = vec![];
    let mut selections = vec![];
    for row in s.execute("MATCH (r:Rhizome)-[:HAS_VERSION]->(v:SkillVersion) RETURN id(v),v.key,v.active,v.payload,v.digest,v.selection").map_err(err)?.rows{
  if row.len()!=6{return Err("skill row arity".into())}
  let key=vs(&row[1])?;let skill:Skill=serde_json::from_str(&vs(&row[3])?).map_err(err)?;
  if key!=skill.key()||vs(&row[4])?!=skill.hash()?||!matches!(vi(&row[2])?,0|1){return Err("skill identity/digest mismatch".into())}
  for d in skill.deps(){expected_links.push((key.clone(),d.clone()));}
  let selection=vs(&row[5])?;
  if !selection.is_empty(){let p:Selection=serde_json::from_str(&selection).map_err(err)?;expected_qualification.push((key.clone(),p.trial_digest.clone()));selections.push(p);}
  else if !skill.deps().is_empty(){return Err("composition missing selection".into())}
  if ids.insert(key,id(&row[0])?).is_some(){return Err("duplicate version id".into())}
  reg.insert(skill,vi(&row[2])?==1)?;
 }
    let mut edges = Vec::new();
    for row in s
        .execute("MATCH (a:SkillVersion)-[:REQUIRES]->(b:SkillVersion) RETURN a.key,b.key")
        .map_err(err)?
        .rows
    {
        edges.push((vs(&row[0])?, vs(&row[1])?));
    }
    edges.sort();
    expected_links.sort();
    if edges != expected_links {
        return Err("dependency graph differs from exact payloads".into());
    }
    let mut qualification = Vec::new();
    for row in s
        .execute("MATCH (v:SkillVersion)-[:QUALIFIED_BY]->(t:Trial) RETURN v.key,t.digest")
        .map_err(err)?
        .rows
    {
        qualification.push((vs(&row[0])?, vs(&row[1])?));
    }
    qualification.sort();
    expected_qualification.sort();
    if qualification != expected_qualification {
        return Err("qualification link mismatch".into());
    }
    let mut groups = BTreeMap::<(u32, Kind), Vec<Trial>>::new();
    for row in s
        .execute("MATCH (r:Rhizome)-[:HAS_TRIAL]->(t:Trial) RETURN t.payload,t.digest")
        .map_err(err)?
        .rows
    {
        let t: Trial = serde_json::from_str(&vs(&row[0])?).map_err(err)?;
        if t.digest()? != vs(&row[1])? {
            return Err("trial digest mismatch".into());
        }
        verify_proof(&t.proof)?;
        verify_trial(&reg, &t)?;
        groups.entry((t.phase, t.task)).or_default().push(t);
    }
    for trials in groups.values_mut() {
        trials.sort_by_key(|t| t.rank);
        if trials.iter().enumerate().any(|(i, t)| i != t.rank) {
            return Err("missing/duplicate persisted trial".into());
        }
    }
    for picked in &selections {
        let group = groups
            .get(&(picked.phase, picked.task))
            .ok_or("selection without persisted trials")?;
        if select(group)? != *picked {
            return Err("native optimum replay mismatch".into());
        }
        let t = &group[picked.rank];
        let skill = skill_from(t)?;
        if reg.get(&skill.key())?.skill != skill {
            return Err("persisted selected tree mismatch".into());
        }
    }
    let mut counterexamples = vec![];
    for row in s.execute("MATCH (r:Rhizome)-[:HAS_COUNTEREXAMPLE]->(c:Counterexample)-[:REFUTES]->(v:SkillVersion) RETURN c.payload,c.digest,v.key").map_err(err)?.rows{
  let c:Counterexample=serde_json::from_str(&vs(&row[0])?).map_err(err)?;
  if digest(&enc(&c)?)!=vs(&row[1])?||c.key!=vs(&row[2])?||c.actual==c.expected||c.proof.verdict!=-1{return Err("counterexample mismatch".into())}
  verify_proof(&c.proof)?;
  let audit=historical(&reg,std::slice::from_ref(&c.key))?;
  let actual=audit.exec(&c.key,Kind::Raw,c.input)?.1;
  if actual!=c.actual||c.expected!=oracle(Kind::Score,c.input)||prove(&[("observed_match",actual==c.expected)])?!=c.proof{return Err("historical counterexample replay mismatch".into())}
  counterexamples.push(c);
 }
    Ok(Loaded {
        root,
        reg,
        ids,
        edges,
        groups,
        selections,
        counterexamples,
    })
}
fn invalidate(db: &ObrainDB, l: &mut Loaded, start: &str) -> R<Vec<String>> {
    // Reverse transitive closure from actual stored REQUIRES links, not an in-memory invented lineage.
    let mut stale = BTreeSet::from([start.to_string()]);
    loop {
        let old = stale.len();
        for (a, b) in &l.edges {
            if stale.contains(b) {
                stale.insert(a.clone());
            }
        }
        if stale.len() == old {
            break;
        }
    }
    let mut s = db.session();
    s.begin_transaction().map_err(err)?;
    for k in &stale {
        s.set_node_property(
            *l.ids.get(k).ok_or("missing id")?,
            "active",
            Value::Int64(0),
        );
        l.reg.entries.get_mut(k).ok_or("missing version")?.active = false;
    }
    s.commit().map_err(err)?;
    Ok(stale.into_iter().collect())
}
fn negative_contracts(reg: &Registry) -> R<()> {
    let mut elevated = leaf("center", 2, Op::Center);
    elevated.scope = Scope::External;
    let mut copy = reg.clone();
    if copy.insert(elevated, true).is_ok() {
        return Err("scope escalation admitted".into());
    }
    if reg.exec("unknown_external_tool@1", Kind::Raw, 1).is_ok() {
        return Err("ungranted tool executed".into());
    }
    let bad = UsageDesc {
        name: "bad".into(),
        label: None,
        params: vec!["value".into()],
        steps: vec![UsageStep {
            tool: "center".into(),
            args: BTreeMap::from([(
                "value".into(),
                ArgSource::Step {
                    index: 1,
                    field: "value".into(),
                },
            )]),
        }],
    };
    if check_usage(&bad).is_ok() {
        return Err("real descriptor admitted forward reference".into());
    }
    Ok(())
}
fn run() -> R<Json> {
    let dir = tempfile::tempdir().map_err(err)?;
    let db = Arc::new(ObrainDB::open_substrate(dir.path()).map_err(err)?);
    let root = db
        .session()
        .create_node_with_props(&["Rhizome"], [("id", Value::from("synthetic-boutures/1"))]);
    let mut reg = Registry::default();
    let mut ids = BTreeMap::new();
    for p in primitives() {
        let v = write_skill(&db.session(), root, &p, &ids, None)?;
        ids.insert(p.key(), v);
        reg.insert(p, true)?
    }
    let mut first = vec![];
    for goal in [Kind::Scaled, Kind::Adjusted, Kind::Score] {
        first.push(learn(&db, root, &mut reg, &mut ids, 1, goal)?);
    }
    for x in HOLDOUT {
        if reg.exec("raw_score@1", Kind::Raw, *x)?.1 != oracle(Kind::Score, *x) {
            return Err("initial held-out failed".into());
        }
    }
    if reg.get("raw_score@1")?.skill.deps() != ["raw_adjusted@1", "square@1"]
        || reg.get("raw_adjusted@1")?.skill.deps() != ["raw_scaled@1", "adjust@1"]
    {
        return Err("recursive reuse not selected".into());
    }
    negative_contracts(&reg)?;
    db.flush_wal().map_err(err)?;
    drop(db); // Reopen the actual same store; no original registry reused.
    let db = Arc::new(ObrainDB::open_substrate(dir.path()).map_err(err)?);
    let mut l = load(&db)?;
    let actual = l.reg.exec("raw_score@1", Kind::Raw, 35)?.1;
    let expected = oracle(Kind::Score, 35);
    if actual == expected {
        return Err("expected unseen counterexample not reproduced".into());
    }
    let c = Counterexample {
        key: "raw_score@1".into(),
        input: 35,
        expected,
        actual,
        proof: prove(&[("observed_match", actual == expected)])?,
    };
    if c.proof.verdict != -1 {
        return Err("counterexample not refuted".into());
    }
    {
        let s = db.session();
        let payload = enc(&c)?;
        let n = s.create_node_with_props(
            &["Counterexample"],
            [
                ("payload", Value::from(payload.clone())),
                ("digest", Value::from(digest(&payload))),
            ],
        );
        s.create_edge(l.root, n, "HAS_COUNTEREXAMPLE");
        s.create_edge(n, l.ids[&c.key], "REFUTES");
    }
    let stale = invalidate(&db, &mut l, "scale@1")?;
    if stale != vec!["raw_adjusted@1", "raw_scaled@1", "raw_score@1", "scale@1"] {
        return Err(format!("incorrect recursive invalidation {stale:?}"));
    }
    for key in &stale {
        if l.reg.exec(key, l.reg.get(key)?.skill.input, 12).is_ok() {
            return Err("stale skill executed".into());
        }
    }
    let corrected = leaf("scale", 2, Op::ScaleExact);
    let n = {
        let mut s = db.session();
        s.begin_transaction().map_err(err)?;
        let n = write_skill(&s, l.root, &corrected, &l.ids, None)?;
        s.create_edge(n, l.ids["scale@1"], "SUPERSEDES");
        for k in &stale {
            s.create_edge(n, l.ids[k], "INVALIDATES");
        }
        s.commit().map_err(err)?;
        n
    };
    l.ids.insert(corrected.key(), n);
    l.reg.insert(corrected, true)?;
    let mut second = vec![];
    for goal in [Kind::Scaled, Kind::Adjusted, Kind::Score] {
        second.push(learn(&db, l.root, &mut l.reg, &mut l.ids, 2, goal)?);
    }
    if l.reg.get("raw_score@2")?.skill.deps() != ["raw_adjusted@2", "square@1"]
        || l.reg.get("raw_adjusted@2")?.skill.deps() != ["raw_scaled@2", "adjust@1"]
    {
        return Err("requalified recursive reuse not selected".into());
    }
    db.flush_wal().map_err(err)?;
    drop(db);
    let ro = ObrainDB::open_read_only(dir.path()).map_err(err)?;
    let final_state = load(&ro)?;
    if final_state.counterexamples != vec![c.clone()] || final_state.selections.len() != 6 {
        return Err("lost exact history".into());
    }
    for key in &stale {
        if final_state.reg.get(key)?.active {
            return Err("stale reopened as active".into());
        }
    }
    for x in NEW_HOLDOUT {
        if final_state.reg.exec("raw_score@2", Kind::Raw, *x)?.1 != oracle(Kind::Score, *x) {
            return Err("requalification lost on reopen".into());
        }
    }
    let mut invalidation_links = ro
        .session()
        .execute("MATCH (a:SkillVersion)-[:INVALIDATES]->(b:SkillVersion) RETURN a.key,b.key")
        .map_err(err)?
        .rows
        .iter()
        .map(|r| Ok((vs(&r[0])?, vs(&r[1])?)))
        .collect::<R<Vec<_>>>()?;
    invalidation_links.sort();
    let expect_links = stale
        .iter()
        .map(|k| ("scale@2".to_string(), k.clone()))
        .collect::<Vec<_>>();
    if invalidation_links != expect_links {
        return Err("persistent invalidation links missing".into());
    }
    let mut revisions = ro
        .session()
        .execute("MATCH (a:SkillVersion)-[:SUPERSEDES]->(b:SkillVersion) RETURN a.key,b.key")
        .map_err(err)?
        .rows
        .iter()
        .map(|r| Ok((vs(&r[0])?, vs(&r[1])?)))
        .collect::<R<Vec<_>>>()?;
    revisions.sort();
    let mut expected_revs = ["scale", "raw_scaled", "raw_adjusted", "raw_score"]
        .into_iter()
        .map(|n| (format!("{n}@2"), format!("{n}@1")))
        .collect::<Vec<_>>();
    expected_revs.sort();
    if revisions != expected_revs {
        return Err("persistent revision lineage missing".into());
    }
    let shortcut_rejected = final_state.groups[&(1, Kind::Scaled)].iter().any(|t| {
        t.deps == ["shortcut@1"]
            && t.train.iter().all(|o| o.actual == Some(o.expected))
            && t.holdout.iter().any(|o| o.actual != Some(o.expected))
            && !t.accepted()
    });
    if !shortcut_rejected {
        return Err("train-only shortcut wasn't rejected".into());
    }
    let mut rejected_holdout = 0;
    for trials in final_state.groups.values() {
        for t in trials {
            if t.train.iter().all(|o| o.actual == Some(o.expected))
                && t.holdout.iter().any(|o| o.actual != Some(o.expected))
                && !t.accepted()
            {
                rejected_holdout += 1
            }
        }
    }
    if rejected_holdout == 0 {
        return Err("no genuine train-fit/heldout rejection".into());
    }
    let corrected_output = final_state.reg.exec("raw_score@2", Kind::Raw, 35)?.1;
    negative_contracts(&final_state.reg)?;
    Ok(
        json!({"scope":"synthetic pure typed local operations; not general learning, new code, external actions, or permission escalation","root":"one isolated Obrain substrate","initial":first,"requalified":second,"invalidated":stale,"counterexample":{"input":c.input,"actual":c.actual,"expected":c.expected,"refuted":true},"corrected_output":corrected_output,"train_fit_holdout_refusals":rejected_holdout,"versions":final_state.reg.entries.len(),"dependency_edges":final_state.edges.len(),"trials":final_state.groups.values().map(Vec::len).sum::<usize>(),"selections_replayed":final_state.selections.len(),"final_tree_depth":final_state.reg.get("raw_score@2")?.skill.metrics().0,"expanded_leaf_cost":final_state.reg.get("raw_score@2")?.skill.metrics().1,"reopen_verified":true,"scope_refusals_verified":true,"historical_trials_replayed":true,"invalidation_links":invalidation_links.len(),"revision_links":revisions.len(),"shortcut_refused":shortcut_rejected}),
    )
}
fn main() -> R<()> {
    println!("{}", serde_json::to_string_pretty(&run()?).map_err(err)?);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recursive_lifecycle() {
        let r = run().unwrap();
        assert_eq!(r["final_tree_depth"], 3);
        assert_eq!(r["expanded_leaf_cost"], 4);
        assert_eq!(r["corrected_output"], r["counterexample"]["expected"]);
        println!("BOUTURES_WITNESS_TEST={}", enc(&r).unwrap())
    }
}
