//! Bounded native active collection witness. Public synthetic inputs only.
mod math;
mod oracle;
use math::{Model, Observation, Point, Score};
use obrain_common::types::{NodeId, Value};
use obrain_engine::ObrainDB;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;
use this_inert_generator::descent::{self, Below, Limits as DescentLimits, Question, Scales};
use this_inert_generator::resolve::{self, Query, Rule, Theory};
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
fn encode(t: &impl Serialize) -> R<String> {
    serde_json::to_string(t).map_err(err)
}
fn decode<T: for<'a> Deserialize<'a>>(s: &str) -> R<T> {
    serde_json::from_str(s).map_err(err)
}
fn text(v: &Value) -> R<String> {
    match v {
        Value::String(s) => Ok(s.to_string()),
        _ => Err("expected string".into()),
    }
}
fn row_id(v: &Value) -> R<NodeId> {
    match v {
        Value::Int64(i) => Ok(NodeId(u64::try_from(*i).map_err(err)?)),
        _ => Err("expected id".into()),
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Link {
    kind: String,
    to: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Record {
    key: String,
    role: String,
    links: Vec<Link>,
    data: Json,
}
fn link(kind: &str, to: &str) -> Link {
    Link {
        kind: kind.into(),
        to: to.into(),
    }
}
fn rec(key: &str, role: &str, links: Vec<Link>, data: Json) -> Record {
    Record {
        key: key.into(),
        role: role.into(),
        links,
        data,
    }
}
type Snapshot = BTreeMap<String, Record>;
struct Store {
    path: PathBuf,
    db: ObrainDB,
}
impl Store {
    fn new(path: PathBuf) -> R<Self> {
        let db = ObrainDB::open_substrate(&path).map_err(err)?;
        Ok(Self { path, db })
    }
    fn snapshot(&self) -> R<(Snapshot, BTreeMap<String, NodeId>)> {
        let mut map = Snapshot::new();
        let mut ids = BTreeMap::new();
        for r in self
            .db
            .execute("MATCH (n:Catalogue) RETURN id(n),n.key,n.payload,n.digest")
            .map_err(err)?
            .rows
        {
            let id = row_id(&r[0])?;
            let k = text(&r[1])?;
            let payload = text(&r[2])?;
            let hash = text(&r[3])?;
            let rr: Record = decode(&payload)?;
            if rr.key != k
                || encode(&rr)? != payload
                || digest(&payload) != hash
                || ids.insert(k.clone(), id).is_some()
                || map.insert(k, rr).is_some()
            {
                return Err("duplicate or changed record".into());
            }
        }
        let mut actual = Vec::new();
        for r in self
            .db
            .execute("MATCH (a:Catalogue)-[r]->(b:Catalogue) RETURN a.key,type(r),b.key")
            .map_err(err)?
            .rows
        {
            actual.push((text(&r[0])?, text(&r[1])?, text(&r[2])?))
        }
        let mut expected = Vec::new();
        for (k, v) in &map {
            for l in &v.links {
                if !map.contains_key(&l.to) {
                    return Err("missing target".into());
                }
                expected.push((k.clone(), l.kind.clone(), l.to.clone()))
            }
        }
        actual.sort();
        expected.sort();
        if actual != expected {
            return Err("graph edges differ".into());
        }
        Ok((map, ids))
    }
    fn append(&self, r: Record) -> R<()> {
        let (map, ids) = self.snapshot()?;
        if map.contains_key(&r.key) {
            return Err("immutable version already exists".into());
        }
        if r.links.iter().any(|l| !ids.contains_key(&l.to)) {
            return Err("link target absent".into());
        }
        if !["Collection", "SkillVersion", "EvidenceReceipt"].contains(&r.role.as_str())
            || r.links.iter().any(|l| {
                ![
                    "IN_COLLECTION",
                    "REQUIRES_A",
                    "MEASURED",
                    "SELECTED",
                    "QUALIFIES",
                    "REFUSED",
                    "INVALIDATES",
                    "SUPERSEDES",
                ]
                .contains(&l.kind.as_str())
            })
        {
            return Err("unknown role or edge".into());
        }
        let payload = encode(&r)?;
        let id = self.db.create_node_with_props(
            &["Catalogue", r.role.as_str()],
            [
                ("key", Value::from(r.key)),
                ("payload", Value::from(payload.clone())),
                ("digest", Value::from(digest(&payload))),
            ],
        );
        for l in &r.links {
            self.db.create_edge(id, ids[&l.to], &l.kind);
        }
        Ok(())
    }
    /// Real WAL flush followed by close/open; never retain an old in-memory registry.
    fn reopen(self) -> R<(Self, Snapshot)> {
        let before = self.snapshot()?.0;
        self.db.flush_wal().map_err(err)?;
        let path = self.path.clone();
        drop(self);
        let next = Self::new(path)?;
        let after = next.snapshot()?.0;
        if before != after {
            return Err("WAL reopen changed snapshot".into());
        }
        Ok((next, after))
    }
}
fn collection(s: &Store, key: &str, parent: Option<&str>) -> R<()> {
    s.append(rec(
        key,
        "Collection",
        parent
            .map(|p| vec![link("IN_COLLECTION", p)])
            .unwrap_or_default(),
        json!({"schema":"active-collection/1"}),
    ))
}
fn version(s: &Store, key: &str, parent: &str, deps: &[&str], data: Json) -> R<()> {
    let mut ll = vec![link("IN_COLLECTION", parent)];
    for d in deps {
        ll.push(link("REQUIRES_A", d));
    }
    s.append(rec(key, "SkillVersion", ll, data))
}
fn evidence(s: &Store, key: &str, kind: &str, target: &str, data: Json) -> R<()> {
    s.append(rec(key, "EvidenceReceipt", vec![link(kind, target)], data))
}
#[derive(Default, Serialize)]
struct Counts {
    observations: usize,
    fit_values: usize,
    partition_values: usize,
    partitions: usize,
    holdout_values: usize,
    holdout_observations: usize,
    replay_values: usize,
    native_choices: usize,
    native_verdicts: usize,
    wal_reopens: usize,
}
struct Host {
    question: Question,
    chosen: Option<usize>,
}
impl Scales for Host {
    type Part = ();
    fn question(&mut self, _: &()) -> Question {
        self.question.clone()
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
fn choose(worth: &[i64]) -> R<(usize, Json)> {
    if worth.is_empty()
        || worth.len() > 48
        || worth
            .iter()
            .filter(|v| Some(*v) == worth.iter().max())
            .count()
            != 1
    {
        return Err("non-unique or unbounded objective".into());
    }
    let ids = (0..worth.len() as u32).collect::<Vec<_>>();
    let mut host = Host {
        question: Question {
            worth: worth.to_vec(),
            one_of: vec![ids.clone()],
            apart: ids
                .iter()
                .flat_map(|&a| ids.iter().filter(move |&&b| b > a).map(move |&b| [a, b]))
                .collect(),
            needs: vec![],
        },
        chosen: None,
    };
    let out = descent::descend(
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
    let i = host.chosen.ok_or("choice absent")?;
    let scale = out.scales.first().ok_or("scale absent")?;
    if out.scales.len() != 1
        || scale.parts != 1
        || scale.proved != 1
        || scale.cut != 0
        || scale.let_be != 0
        || scale.worth != scale.most
        || scale.worth != worth[i]
        || Some(&scale.worth) != worth.iter().max()
    {
        return Err("selection not certified".into());
    }
    Ok((
        i,
        json!({"worth":worth,"selected":i,"proved":scale.proved,"most":scale.most,"steps":out.steps}),
    ))
}
fn eligibility(eligible: &[bool]) -> R<Json> {
    let mut t = Theory::new();
    let mut choices = Vec::new();
    for (i, &ok) in eligible.iter().enumerate() {
        let l = t.claim(&format!("option_{i}"))?;
        let a = t.claim(&format!("eligible_{i}"))?;
        t.known(if ok { a } else { !a })?;
        t.implies(l, a)?;
        choices.push(l);
    }
    // With no or multiple eligible alternatives, prove only the explicitly determined
    // candidate membership and never force selection. A unique winner permits exactly-one.
    if eligible.iter().any(|&v| v) {
        t.rule(Rule::exactly(1, choices.iter().copied()))?;
    }
    let q = Query {
        why: choices,
        ..Query::default()
    };
    let ans = t.resolve(&q, resolve::Limits::DEFAULT);
    if !ans.matches_theory(&t) || !ans.known_holds() {
        return Err("theory inadmissible".into());
    }
    let p = ans.json(&t);
    let proved = p["why"].as_array().ok_or("missing verdicts")?;
    if proved.len() != eligible.len() {
        return Err("incomplete why".into());
    }
    let unique = eligible.iter().filter(|&&v| v).count() == 1;
    for i in 0..eligible.len() {
        let w = proved
            .iter()
            .find(|w| w["literal"] == format!("option_{i}"))
            .ok_or("missing named verdict")?;
        let expected = if !eligible[i] {
            "ruled_out"
        } else if unique {
            "follows"
        } else {
            "open"
        };
        if w["verdict"] != expected || w["proved"] != (expected != "open") {
            return Err("candidate verdict mismatch".into());
        }
    }
    Ok(p)
}
fn invalidation(map: &Snapshot) -> BTreeSet<String> {
    let mut stale: BTreeSet<_> = map
        .values()
        .flat_map(|r| {
            r.links
                .iter()
                .filter(|l| l.kind == "INVALIDATES")
                .map(|l| l.to.clone())
        })
        .collect();
    loop {
        let previous = stale.len();
        for r in map.values() {
            if r.links
                .iter()
                .any(|l| l.kind == "REQUIRES_A" && stale.contains(&l.to))
            {
                stale.insert(r.key.clone());
            }
        }
        if stale.len() == previous {
            return stale;
        }
    }
}
fn observations(map: &Snapshot, trial: &str) -> R<Vec<Observation>> {
    let mut v = Vec::new();
    for r in map.values() {
        if r.links
            .iter()
            .any(|l| l.kind == "MEASURED" && l.to == trial)
        {
            v.push((
                decode(&encode(&r.data["point"])?)?,
                r.data["value"].as_i64().ok_or("missing value")?,
            ));
        }
    }
    v.sort();
    Ok(v)
}
fn fit_count(models: &[Model], obs: Observation, counts: &mut usize) -> Vec<Model> {
    *counts += models.len();
    math::fit(models, &[obs])
}
fn ranking(ms: &[Model], available: &[Point], c: &mut Counts) -> R<(usize, Json)> {
    let rank = math::ranks(ms, available);
    c.partitions += rank.len();
    c.partition_values += rank.len() * ms.len();
    for (i, &p) in available.iter().enumerate() {
        if rank[i] != math::oracle_rank(ms, p, i) {
            return Err("independent partition score differs".into());
        }
    }
    let mut sorted: Vec<Score> = rank.clone();
    sorted.sort();
    let worth: Vec<_> = rank
        .iter()
        .map(|r| {
            i64::try_from(sorted.len() - sorted.binary_search(r).expect("score identity"))
                .expect("bounded rank")
        })
        .collect();
    let (i, receipt) = choose(&worth)?;
    c.native_choices += 1;
    if rank[i] != *rank.iter().min().ok_or("no score")? {
        return Err("native optimum differs".into());
    }
    Ok((
        i,
        json!({"receipt":receipt,"scores":rank.iter().map(|v|[v.0 as i64,v.1 as i64,v.2,v.3 as i64]).collect::<Vec<_>>(),"available":available,"models":ms}),
    ))
}
#[derive(Serialize)]
struct Outcome {
    fixture: String,
    observations: Vec<Observation>,
    survivors: Vec<Model>,
    heldout: usize,
    qualified: bool,
    reused: bool,
    group: Option<String>,
}
fn learn(
    mut s: Store,
    fixture: &str,
    tag: &str,
    budget: usize,
    seed: Option<Observation>,
    c: &mut Counts,
) -> R<(Store, Outcome)> {
    if budget > 3 {
        return Err("budget out of fixture".into());
    }
    collection(&s, tag, Some("contexts"))?;
    let trial = format!("{tag}/trial");
    version(
        &s,
        &trial,
        tag,
        &["norm2@1"],
        json!({"scope":"bounded synthetic","budget":budget}),
    )?;
    let models = math::models();
    let mut surviving = models.clone();
    let mut obs = Vec::new();
    if let Some(o) = seed {
        if budget == 0 {
            return Err("seed violates budget".into());
        }
        surviving = fit_count(&surviving, o, &mut c.fit_values);
        obs.push(o);
        evidence(
            &s,
            &format!("{tag}/seed"),
            "MEASURED",
            &trial,
            json!({"point":o.0,"value":o.1,"origin":"measured counterexample"}),
        )?;
    }
    while obs.len() < budget && surviving.len() > 1 {
        let available: Vec<_> = math::probes()
            .into_iter()
            .filter(|p| !obs.iter().any(|o| o.0 == *p))
            .collect();
        let (i, ranking) = ranking(&surviving, &available, c)?;
        let p = available[i];
        let o = (p, oracle::observe(fixture, p));
        c.observations += 1;
        surviving = fit_count(&surviving, o, &mut c.fit_values);
        obs.push(o);
        evidence(
            &s,
            &format!("{tag}/measure/{}", obs.len()),
            "MEASURED",
            &trial,
            json!({"point":p,"value":o.1,"ranking":ranking}),
        )?;
        let (new, snap) = s.reopen()?;
        s = new;
        c.wal_reopens += 1;
        let stored = observations(&snap, &trial)?;
        let mut rebuild = models.clone();
        for r in stored {
            rebuild = fit_count(&rebuild, r, &mut c.replay_values);
        }
        if rebuild != surviving {
            return Err("reconstructed survivor set differs".into());
        }
    }
    let eligible: Vec<_> = models.iter().map(|m| surviving.contains(m)).collect();
    let proof = eligibility(&eligible)?;
    c.native_verdicts += eligible.len();
    let selected = surviving.len() == 1;
    let (mut heldout, mut group, mut reused) = (0, None, false);
    let qualified = selected && {
        let m = surviving[0];
        for p in math::holdout() {
            c.holdout_values += 1;
            c.holdout_observations += 1;
            if math::value(m, p) != Some(oracle::observe(fixture, p)) {
                return Err("independent signed holdout differs".into());
            }
            heldout += 1;
        }
        true
    };
    if qualified {
        let m = surviving[0];
        let g = format!("group/{}", digest(&encode(&m)?));
        let known = s.snapshot()?.0.contains_key(&g);
        reused = known;
        if !known {
            collection(&s, &g, Some("discovered"))?;
            version(
                &s,
                &format!("{g}/model@1"),
                &g,
                &["norm2@1"],
                json!({"model":m,"unit":"mm","bounds":1000}),
            )?;
        }
        let key = format!("{tag}/qualified@1");
        version(
            &s,
            &key,
            tag,
            &[&format!("{g}/model@1")],
            json!({"scope":"signed synthetic holdout","model":m,"unit":"mm"}),
        )?;
        evidence(
            &s,
            &format!("{tag}/qualifies"),
            "QUALIFIES",
            &key,
            json!({"eligible":eligible,"proof":proof,"observations":obs,"heldout":heldout}),
        )?;
        group = Some(g);
    } else {
        evidence(
            &s,
            &format!("{tag}/refusal"),
            "REFUSED",
            &trial,
            json!({"eligible":eligible,"proof":proof,"observation_budget":budget,"reason":if surviving.is_empty(){"outside family"}else{"budget or ambiguity"}}),
        )?;
    }
    let (new, _) = s.reopen()?;
    c.wal_reopens += 1;
    Ok((
        new,
        Outcome {
            fixture: tag.into(),
            observations: obs,
            survivors: surviving,
            heldout,
            qualified,
            reused,
            group,
        },
    ))
}
fn replay(map: &Snapshot) -> R<(usize, usize)> {
    let (mut choices, mut verdicts) = (0, 0);
    for r in map.values() {
        if let Some(p) = r.data.get("ranking") {
            let ms: Vec<Model> = serde_json::from_value(p["models"].clone()).map_err(err)?;
            let available: Vec<Point> =
                serde_json::from_value(p["available"].clone()).map_err(err)?;
            let (_, actual) = ranking(&ms, &available, &mut Counts::default())?;
            if actual != *p {
                return Err("native optimum replay changed".into());
            }
            choices += 1;
        }
        if let Some(e) = r.data.get("eligible") {
            let a: Vec<bool> = serde_json::from_value(e.clone()).map_err(err)?;
            if eligibility(&a)? != r.data["proof"] {
                return Err("native verdict replay changed".into());
            }
            verdicts += a.len();
        }
    }
    Ok((choices, verdicts))
}
fn stale_proof(map: &Snapshot) -> R<Json> {
    let mut theory = Theory::new();
    let mut l = BTreeMap::new();
    let mut names = BTreeMap::new();
    for key in map.keys() {
        let atom = format!("stale_{}", l.len());
        l.insert(key.clone(), theory.claim(&atom)?);
        names.insert(key.clone(), atom);
    }
    for r in map.values() {
        for edge in &r.links {
            if edge.kind == "INVALIDATES" {
                theory.known(l[&edge.to])?;
            } else if edge.kind == "REQUIRES_A" {
                theory.implies(l[&edge.to], l[&r.key])?;
            }
        }
    }
    let keys = [
        "acoustic_v1/qualified@1",
        "code_v1/qualified@1",
        "gesture_v1/qualified@1",
        "acoustic_v2/qualified@1",
    ];
    let query = Query {
        why: keys.iter().map(|k| l[*k]).collect(),
        ..Query::default()
    };
    let answer = theory.resolve(&query, resolve::Limits::DEFAULT);
    if !answer.matches_theory(&theory) || !answer.known_holds() {
        return Err("invalid stale theory".into());
    }
    let proof = answer.json(&theory);
    let why = proof["why"].as_array().ok_or("missing stale verdicts")?;
    if why.len() != 4 {
        return Err("missing stale verdict".into());
    }
    for (i, key) in keys.iter().enumerate() {
        let w = why
            .iter()
            .find(|w| w["literal"] == names[*key])
            .ok_or("missing named stale verdict")?;
        if w["verdict"] != if i == 0 { "follows" } else { "open" } || w["proved"] != (i == 0) {
            return Err("stale isolation not certified".into());
        }
    }
    Ok(proof)
}
fn replay_holdout(map: &Snapshot, outcomes: &[Outcome]) -> R<usize> {
    let mut n = 0;
    for o in outcomes.iter().filter(|o| o.qualified) {
        let r = map
            .get(&format!("{}/qualified@1", o.fixture))
            .ok_or("missing qualified version")?;
        let m: Model = serde_json::from_value(r.data["model"].clone()).map_err(err)?;
        if o.survivors != vec![m] {
            return Err("stored model differs".into());
        }
        let obs = observations(map, &format!("{}/trial", o.fixture))?;
        if math::fit(&math::models(), &obs) != vec![m] {
            return Err("stored observations disagree".into());
        }
        for p in math::holdout() {
            if math::value(m, p) != Some(oracle::observe(&o.fixture, p)) {
                return Err("reopened independent signed holdout differs".into());
            }
            n += 1;
        }
    }
    Ok(n)
}
fn baseline(fixture: &str, fixed: bool) -> R<(Vec<Model>, usize, usize)> {
    let mut ids = math::models();
    let (mut n, mut count) = (0, 0);
    for p in if fixed {
        vec![(1, 0), (0, 1), (1, 1)]
    } else {
        math::probes()
    } {
        if fixed && ids.len() <= 1 {
            break;
        }
        let o = (p, oracle::observe(fixture, p));
        n += 1;
        ids = fit_count(&ids, o, &mut count);
    }
    Ok((ids, n, count))
}
fn run(out: &Path) -> R<Json> {
    std::fs::create_dir(out).map_err(err)?;
    let mut store = Store::new(out.join("synthetic.obrain"))?;
    let mut counts = Counts::default();
    collection(&store, "all", None)?;
    for g in ["geometry", "discovered", "contexts"] {
        collection(&store, g, Some("all"))?
    }
    version(
        &store,
        "norm2@1",
        "geometry",
        &[],
        json!({"kind":"fixed planar metric","unit":"mm"}),
    )?;
    let start = Instant::now();
    let mut outcomes = Vec::new();
    for f in &oracle::FIXTURES[..6] {
        let (next, o) = learn(store, f, f, 3, None, &mut counts)?;
        store = next;
        if !o.qualified {
            return Err("expected heldout qualification".into());
        }
        outcomes.push(o);
    }
    let old = store.snapshot()?.0;
    let first = &outcomes[0];
    if first.fixture != "acoustic_v1" || !first.qualified {
        return Err("fixture ordering".into());
    }
    let p = (0, 1);
    let fresh = (p, oracle::observe("acoustic_v2", p));
    counts.observations += 1;
    let old_value = math::value(first.survivors[0], p).ok_or("old prediction")?;
    if old_value == fresh.1 {
        return Err("counterexample absent".into());
    }
    evidence(
        &store,
        "acoustic-counterexample",
        "INVALIDATES",
        "acoustic_v1/qualified@1",
        json!({"point":p,"old":old_value,"observed":fresh.1}),
    )?;
    let (next, revision) = learn(
        store,
        "acoustic_v2",
        "acoustic_v2",
        3,
        Some(fresh),
        &mut counts,
    )?;
    store = next;
    if !revision.qualified {
        return Err("requalification absent".into());
    }
    outcomes.push(revision);
    // Explicit immutable relation rather than updating an old node.
    evidence(
        &store,
        "acoustic-revision",
        "SUPERSEDES",
        "acoustic_v1/qualified@1",
        json!({"new":"acoustic_v2/qualified@1"}),
    )?;
    let (next, bad) = learn(
        store,
        "out_of_family",
        "out_of_family",
        3,
        None,
        &mut counts,
    )?;
    store = next;
    if bad.qualified || !bad.survivors.is_empty() {
        return Err("out-of-family false green".into());
    }
    outcomes.push(bad);
    let (next, budget) = learn(store, "code_v1", "budget_zero", 0, None, &mut counts)?;
    store = next;
    if budget.qualified || budget.survivors.len() != 48 {
        return Err("budget false green".into());
    }
    let (store, map) = store.reopen()?;
    counts.wal_reopens += 1;
    let active_ms = start.elapsed().as_secs_f64() * 1000.;
    for (k, v) in &old {
        if map.get(k) != Some(v) {
            return Err("old record mutated".into());
        }
    }
    if invalidation(&map) != BTreeSet::from(["acoustic_v1/qualified@1".into()]) {
        return Err("unrelated version invalidated".into());
    }
    let replayed = replay(&map)?;
    let stale = stale_proof(&map)?;
    let reopened_holdout = replay_holdout(&map, &outcomes)?;
    if reopened_holdout != 336 {
        return Err("reopened holdout count".into());
    }
    if replayed != (counts.native_choices, counts.native_verdicts) {
        return Err("proof replay inventory differs".into());
    }
    let groups: BTreeSet<_> = outcomes.iter().filter_map(|o| o.group.clone()).collect();
    let reused = outcomes.iter().filter(|o| o.reused).count();
    let holdout: usize = outcomes.iter().map(|o| o.heldout).sum();
    let (mut bo, mut bv, mut fo, mut fv) = (0, 0, 0, 0);
    let t = Instant::now();
    for o in &outcomes {
        let (ids, n, v) = baseline(&o.fixture, false)?;
        if ids != o.survivors {
            return Err("exhaustive baseline differs".into());
        }
        bo += n;
        bv += v;
    }
    let exhaustive_ms = t.elapsed().as_secs_f64() * 1000.;
    let t = Instant::now();
    for o in &outcomes {
        let (ids, n, v) = baseline(&o.fixture, true)?;
        if ids != o.survivors {
            return Err("expert fixed baseline differs".into());
        }
        fo += n;
        fv += v;
    }
    let expert_ms = t.elapsed().as_secs_f64() * 1000.;
    if groups.len() != 5
        || reused != 2
        || holdout != 336
        || counts.observations != 11
        || bo != 200
        || fo != 22
    {
        return Err("predeclared fixture qualification changed".into());
    }
    drop(store);
    let archive = encode(&map)?;
    std::fs::write(out.join("snapshot.json"), &archive).map_err(err)?;
    Ok(
        json!({"scope":"bounded synthetic finite geometry; no physical or general cognition claim","outcomes":outcomes,"zero_budget":budget,"counts":counts,"qualified_holdout":holdout,"groups":groups.len(),"reused_groups":reused,"old_records_preserved":old.len(),"invalidated":invalidation(&map),"native_choices_replayed":replayed.0,"native_stale_proof":stale,"reopened_holdout":reopened_holdout,"native_verdicts_replayed":replayed.1,"wal_reopen_exact":true,"graph_hash":digest(&archive),"nodes":map.len(),"exhaustive":{"observations":bo,"fit_values":bv,"train_only_ms":exhaustive_ms},"expert_fixed":{"observations":fo,"fit_values":fv,"train_only_ms":expert_ms},"active_full_ms":active_ms,"cpu_speedup_claim":false}),
    )
}
fn main() -> R<()> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: this-active-boutures-witness NEW_DIRECTORY")?;
    let receipt = run(Path::new(&path))?;
    println!("{}", serde_json::to_string_pretty(&receipt).map_err(err)?);
    Ok(())
}
