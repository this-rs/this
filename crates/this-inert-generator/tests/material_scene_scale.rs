//! Test-only scaling witness for static rendering material readiness.
//! Scene -> visible rooms -> objects -> material parameters (no general graph API).
use std::collections::{BTreeMap, BTreeSet};
use std::hint::black_box;
use std::time::{Duration, Instant};
use this_inert_generator::resolve::{Answer, Level, Limits, Lit, Query, Rule, Theory, Verdict};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Scene(u32),
    Room(u32),
    Binding(u32),
    Roughness(u32),
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Ids(Vec<u32>),
    Milli(i32),
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Row {
    revision: u64,
    value: Option<Value>,
}
type Source = BTreeMap<Key, Row>;
type Edit = (Key, Option<Value>);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Readiness {
    Ready,
    Refused,
    Unsettled,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Receipt {
    scene: u32,
    result: Readiness,
    evidence: BTreeMap<Key, Row>,
}
const FAN: u32 = 10;
const SIZES: [u32; 3] = [100, 1000, 10000];

fn initial(n: u32) -> Source {
    assert!(SIZES.contains(&n));
    let groups = n.div_ceil(FAN);
    let mut source = Source::new();
    let mut insert = |key, value| {
        assert!(
            source
                .insert(
                    key,
                    Row {
                        revision: 0,
                        value: Some(value)
                    }
                )
                .is_none()
        );
    };
    for g in 0..groups {
        insert(
            Key::Room(2 * n + g),
            Value::Ids(vec![4 * n + 2 * g, 4 * n + 2 * g + 1]),
        );
        insert(Key::Binding(4 * n + 2 * g), Value::Ids(vec![n + g]));
        insert(Key::Binding(4 * n + 2 * g + 1), Value::Ids(vec![n + g]));
        insert(Key::Roughness(n + g), Value::Milli(600));
    }
    for i in 0..n {
        let g = i / FAN;
        insert(Key::Scene(i), Value::Ids(vec![2 * i, 2 * i + 1, 2 * n + g]));
        for k in 0..2 {
            insert(
                Key::Room(2 * i + k),
                Value::Ids(vec![4 * i + 2 * k, 4 * i + 2 * k + 1]),
            );
        }
        for k in 0..4 {
            insert(
                Key::Binding(4 * i + k),
                Value::Ids(vec![if k == 0 { i } else { n + g }]),
            );
        }
        insert(Key::Roughness(i), Value::Milli(450));
    }
    source
}
fn current(source: &Source, key: Key) -> Row {
    source.get(&key).cloned().unwrap_or_default()
}
fn change(source: &mut Source, key: Key, value: Option<Value>) -> bool {
    let old = current(source, key);
    if old.value == value {
        return false;
    }
    source.insert(
        key,
        Row {
            revision: old.revision.checked_add(1).unwrap(),
            value,
        },
    );
    true
}

struct Phase {
    name: &'static str,
    edits: Vec<Edit>,
}
fn phases(n: u32) -> Vec<Phase> {
    let groups = n.div_ceil(FAN);
    let low = groups.div_ceil(100).max(1);
    let high = groups.div_ceil(2);
    let last = n - 1;
    let mid = n / 2;
    let rooms = vec![2 * last, 2 * last + 1, 2 * n + last / FAN];
    let mut bridge = rooms.clone();
    bridge.push(2 * n); // same real shared room, newly visible to one scene
    vec![
        Phase {
            name: "base",
            edits: vec![],
        },
        Phase {
            name: "noop",
            edits: vec![(Key::Roughness(n), Some(Value::Milli(600)))],
        },
        Phase {
            name: "low",
            edits: (0..low)
                .map(|g| (Key::Roughness(n + g), Some(Value::Milli(1200))))
                .collect(),
        },
        Phase {
            name: "bridge",
            edits: vec![(Key::Scene(last), Some(Value::Ids(bridge)))],
        },
        Phase {
            name: "remove-binding",
            edits: vec![(Key::Binding(4 * mid), None)],
        },
        Phase {
            name: "high",
            edits: (0..high)
                .map(|g| {
                    (
                        Key::Roughness(n + g),
                        Some(Value::Milli(if g < low { 350 } else { -1 })),
                    )
                })
                .collect(),
        },
        Phase {
            name: "restore-links",
            edits: vec![
                (Key::Scene(last), Some(Value::Ids(rooms))),
                (Key::Binding(4 * mid), Some(Value::Ids(vec![mid]))),
            ],
        },
        Phase {
            name: "restore-finishes",
            edits: (0..high)
                .map(|g| (Key::Roughness(n + g), Some(Value::Milli(600))))
                .collect(),
        },
    ]
}

// Independent oracle reads the entire visible material relation path on every call.
// It does not construct receipts and knows neither cache nor reverse index.
fn full(source: &Source, scene: u32) -> Readiness {
    let get = |key| source.get(&key).and_then(|r| r.value.as_ref());
    let Some(Value::Ids(rooms)) = get(Key::Scene(scene)) else {
        return Readiness::Unsettled;
    };
    let mut known = !rooms.is_empty();
    for &room in rooms {
        let Some(Value::Ids(objects)) = get(Key::Room(room)) else {
            known = false;
            continue;
        };
        if objects.is_empty() {
            known = false;
        }
        for &object in objects {
            let Some(Value::Ids(materials)) = get(Key::Binding(object)) else {
                known = false;
                continue;
            };
            let [material] = materials.as_slice() else {
                known = false;
                continue;
            };
            match get(Key::Roughness(*material)) {
                Some(Value::Milli(r)) if !(0..=1000).contains(r) => return Readiness::Refused,
                Some(Value::Milli(_)) => {}
                _ => known = false,
            }
        }
    }
    if known {
        Readiness::Ready
    } else {
        Readiness::Unsettled
    }
}

fn measured(source: &Source, scene: u32) -> Receipt {
    let mut evidence = BTreeMap::new();
    let mut read = |key| {
        let row = current(source, key);
        evidence.insert(key, row.clone());
        row.value
    };
    let mut missing = false;
    let mut bad = false;
    match read(Key::Scene(scene)) {
        Some(Value::Ids(rooms)) if !rooms.is_empty() => {
            for room in rooms {
                match read(Key::Room(room)) {
                    Some(Value::Ids(objects)) if !objects.is_empty() => {
                        for object in objects {
                            match read(Key::Binding(object)) {
                                Some(Value::Ids(materials)) if materials.len() == 1 => {
                                    match read(Key::Roughness(materials[0])) {
                                        Some(Value::Milli(r)) => bad |= !(0..=1000).contains(&r),
                                        _ => missing = true,
                                    }
                                }
                                _ => missing = true,
                            }
                        }
                    }
                    _ => missing = true,
                }
            }
        }
        _ => missing = true,
    }
    Receipt {
        scene,
        result: if bad {
            Readiness::Refused
        } else if missing {
            Readiness::Unsettled
        } else {
            Readiness::Ready
        },
        evidence,
    }
}
// Exact value plus revision, typed and length checked for the bounded fixture.
fn row_name(key: Key, row: &Row) -> String {
    let key = match key {
        Key::Scene(i) => format!("s{i}"),
        Key::Room(i) => format!("r{i}"),
        Key::Binding(i) => format!("o{i}"),
        Key::Roughness(i) => format!("m{i}"),
    };
    let value = match &row.value {
        None => "none".to_owned(),
        Some(Value::Milli(r)) => format!("v{r}"),
        Some(Value::Ids(ids)) => format!(
            "l{}",
            ids.iter().map(u32::to_string).collect::<Vec<_>>().join(".")
        ),
    };
    let name = format!("measured:{key}:{}:{value}", row.revision);
    assert!(name.len() <= 64);
    name
}
fn theory(source: &Source, receipt: &Receipt) -> Option<(Theory, Lit)> {
    // Same full independent admission replay as original #680.
    if measured(source, receipt.scene) != *receipt {
        return None;
    }
    let mut t = Theory::new();
    let ready = t
        .claim(&format!("scene-{}:render-materials-ready", receipt.scene))
        .unwrap();
    let mut facts = Vec::new();
    for (key, row) in &receipt.evidence {
        let fact = t.claim(&row_name(*key, row)).unwrap();
        t.known(fact).unwrap();
        facts.push(fact);
    }
    match receipt.result {
        Readiness::Ready => {
            t.rule(Rule::when(facts).then([ready])).unwrap();
        }
        Readiness::Refused => {
            t.rule(Rule::when(facts).then([!ready])).unwrap();
        }
        Readiness::Unsettled => {}
    }
    Some((t, ready))
}
fn check(answer: &Answer, t: &Theory, state: Readiness) {
    assert!(answer.matches_theory(t));
    let reason = &answer.reasons()[0];
    match state {
        Readiness::Ready => {
            assert_eq!(reason.verdict, Verdict::Follows);
            assert_eq!(reason.level, Some(Level::Certain));
            assert!(reason.proof.is_some());
        }
        Readiness::Refused => {
            assert_eq!(reason.verdict, Verdict::RuledOut);
            assert_eq!(reason.level, Some(Level::Certain));
            assert!(reason.proof.is_some());
        }
        Readiness::Unsettled => assert!(!matches!(
            reason.verdict,
            Verdict::Follows | Verdict::RuledOut
        )),
    }
    let _ = black_box(reason);
}

// Test-only exact call scope; no general-purpose proof store.
const MATERIAL_RULE_VERSION: u32 = 1;
#[derive(Clone, Debug, PartialEq, Eq)]
struct ExactMaterialCall {
    scene: u32,
    rule_version: u32,
    query: Query,
    limits: Limits,
}
impl ExactMaterialCall {
    fn new(scene: u32, query: Query, limits: Limits) -> Self {
        Self {
            scene,
            rule_version: MATERIAL_RULE_VERSION,
            query,
            limits,
        }
    }
}
fn reusable(a: &Answer, old: &ExactMaterialCall, new: &ExactMaterialCall, t: &Theory) -> bool {
    old == new && a.matches_theory(t)
}
fn certified_result(a: &Answer) -> bool {
    let r = &a.reasons()[0];
    matches!(r.verdict, Verdict::Follows | Verdict::RuledOut)
        && r.level == Some(Level::Certain)
        && r.proof.is_some()
}

struct Cache {
    source: Source,
    receipts: BTreeMap<u32, Receipt>,
    reverse: BTreeMap<Key, BTreeSet<u32>>,
    evaluations: usize,
}
impl Cache {
    fn new(n: u32) -> Self {
        Self {
            source: initial(n),
            receipts: BTreeMap::new(),
            reverse: BTreeMap::new(),
            evaluations: 0,
        }
    }
    fn evict(&mut self, scene: u32) {
        if let Some(old) = self.receipts.remove(&scene) {
            for key in old.evidence.keys() {
                if let Some(scenes) = self.reverse.get_mut(key) {
                    scenes.remove(&scene);
                }
            }
        }
    }
    fn change(&mut self, key: Key, value: Option<Value>) -> bool {
        if !change(&mut self.source, key, value) {
            return false;
        }
        let affected = self.reverse.get(&key).cloned().unwrap_or_default();
        for scene in affected {
            self.evict(scene);
        }
        true
    }
    fn get(&mut self, scene: u32) -> Receipt {
        if let Some(receipt) = self.receipts.get(&scene) {
            if receipt
                .evidence
                .iter()
                .all(|(key, row)| current(&self.source, *key) == *row)
            {
                return receipt.clone();
            }
        }
        self.evict(scene);
        self.evaluations += 1;
        let receipt = measured(&self.source, scene);
        for key in receipt.evidence.keys() {
            self.reverse.entry(*key).or_default().insert(scene);
        }
        self.receipts.insert(scene, receipt.clone());
        receipt
    }
}
enum Store {
    Plain(Source),
    Cached(Cache),
}
impl Store {
    fn source(&self) -> &Source {
        match self {
            Self::Plain(s) => s,
            Self::Cached(c) => &c.source,
        }
    }
    fn edit(&mut self, key: Key, value: Option<Value>) -> bool {
        match self {
            Self::Plain(s) => change(s, key, value),
            Self::Cached(c) => c.change(key, value),
        }
    }
    fn receipt(&mut self, scene: u32) -> Receipt {
        match self {
            Self::Plain(s) => measured(s, scene),
            Self::Cached(c) => c.get(scene),
        }
    }
    fn evals(&self) -> usize {
        match self {
            Self::Plain(_) => 0,
            Self::Cached(c) => c.evaluations,
        }
    }
    // Untimed exact cardinalities, not a byte-size estimate.
    fn footprint(&self, answers: usize) -> [usize; 6] {
        match self {
            Self::Plain(s) => [s.len(), 0, 0, 0, 0, answers],
            Self::Cached(c) => [
                c.source.len(),
                c.receipts.len(),
                c.receipts.values().map(|r| r.evidence.len()).sum(),
                c.reverse.len(),
                c.reverse.values().map(BTreeSet::len).sum(),
                answers,
            ],
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Readiness,
    Fresh,
    Cached,
    Answer,
}
impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Readiness => "readiness",
            Self::Fresh => "fresh",
            Self::Cached => "cached",
            Self::Answer => "answer",
        }
    }
}
fn expected(n: u32, phases: &[Phase]) -> Vec<Vec<Readiness>> {
    let mut s = initial(n);
    phases
        .iter()
        .map(|p| {
            for (k, v) in &p.edits {
                // Independent state transition, including missing-row revision zero.
                let changed = s.get(k).map(|row| &row.value).unwrap_or(&None) != v;
                if changed {
                    let revision = s
                        .get(k)
                        .map_or(0, |row| row.revision)
                        .checked_add(1)
                        .unwrap();
                    s.insert(
                        *k,
                        Row {
                            revision,
                            value: v.clone(),
                        },
                    );
                }
            }
            (0..n).map(|i| full(&s, i)).collect()
        })
        .collect()
}
#[derive(Debug)]
struct Run {
    elapsed: Duration,
    builds: usize,
    solves: usize,
    hits: usize,
}
fn run(n: u32, mode: Mode, phases: &[Phase], expected: &[Vec<Readiness>], report: bool) -> Run {
    let start = Instant::now();
    let mut store = if matches!(mode, Mode::Cached | Mode::Answer) {
        Store::Cached(Cache::new(n))
    } else {
        Store::Plain(initial(n))
    };
    let mut answers: BTreeMap<u32, Answer> = BTreeMap::new();
    let setup = start.elapsed();
    let mut elapsed = setup;
    let mut builds = 0;
    let mut solves = 0;
    let mut hits = 0;
    let mut peak = [0usize; 6];
    for (index, p) in phases.iter().enumerate() {
        let before = store.evals();
        let init = Instant::now();
        let changes = p
            .edits
            .iter()
            .filter(|(k, v)| store.edit(*k, v.clone()))
            .count();
        let mutation = init.elapsed();
        let prior_solves = solves;
        let prior_hits = hits;
        let mut states = Vec::with_capacity(n as usize);
        let init = Instant::now();
        for scene in 0..n {
            if mode == Mode::Readiness {
                states.push(black_box(full(store.source(), scene)));
                continue;
            }
            let receipt = store.receipt(scene);
            let (t, ready) = theory(store.source(), &receipt).unwrap();
            let q = Query {
                why: vec![ready],
                repairs: 1,
                consequences: false,
            };
            if mode == Mode::Answer {
                if answers.get(&scene).is_some_and(|a| a.matches_theory(&t)) {
                    hits += 1;
                } else {
                    solves += 1;
                    answers.insert(scene, t.resolve(&q, Limits::DEFAULT));
                }
                check(&answers[&scene], &t, receipt.result);
            } else {
                solves += 1;
                check(&t.resolve(&q, Limits::DEFAULT), &t, receipt.result);
            }
            states.push(black_box(receipt.result));
        }
        let query = init.elapsed();
        // Compare and collect resident counts outside the measured operation spans.
        assert_eq!(states, expected[index], "{}", p.name);
        let new_builds = if mode == Mode::Fresh {
            n as usize
        } else {
            store.evals() - before
        };
        builds += new_builds;
        let counts = store.footprint(answers.len());
        for (p, n) in peak.iter_mut().zip(counts) {
            *p = (*p).max(n);
        }
        let state_changes = if index == 0 {
            0
        } else {
            states
                .iter()
                .zip(&expected[index - 1])
                .filter(|(a, b)| a != b)
                .count()
        };
        let dispose = Instant::now();
        drop(states);
        let output_drop = dispose.elapsed();
        elapsed += mutation + query + output_drop;
        if report {
            println!(
                "material_scale scenes={} mode={} phase={} updates={} changed={} states_changed={} queries={} mutation_ns={} query_ns={} output_drop_ns={} receipt_builds={} native_resolves={} answer_hits={} footprint={:?}",
                n,
                mode.name(),
                p.name,
                p.edits.len(),
                changes,
                state_changes,
                n,
                mutation.as_nanos(),
                query.as_nanos(),
                output_drop.as_nanos(),
                new_builds,
                solves - prior_solves,
                hits - prior_hits,
                counts
            );
        }
    }
    let dispose = Instant::now();
    drop(answers);
    drop(store);
    let destruction = dispose.elapsed();
    elapsed += destruction;
    let count = (n as usize) * phases.len();
    assert_eq!(
        solves + hits,
        if mode == Mode::Readiness { 0 } else { count }
    );
    if mode == Mode::Answer {
        assert_eq!(
            builds, solves,
            "all changes of the receipt revision are reflected in the exact theory"
        );
    }
    if report {
        println!(
            "material_scale_total scenes={} mode={} queries={} elapsed_ns={} setup_ns={} drop_ns={} ns_per_query={:.1} receipt_builds={} native_resolves={} answer_hits={} peak_footprint={:?}",
            n,
            mode.name(),
            count,
            elapsed.as_nanos(),
            setup.as_nanos(),
            destruction.as_nanos(),
            elapsed.as_nanos() as f64 / count as f64,
            builds,
            solves,
            hits,
            peak
        );
    }
    Run {
        elapsed,
        builds,
        solves,
        hits,
    }
}

#[test]
fn scaled_material_scene_parity_small() {
    let n = 100;
    let phases = phases(n);
    let expected = expected(n, &phases);
    let fresh = run(n, Mode::Fresh, &phases, &expected, false);
    let answer = run(n, Mode::Answer, &phases, &expected, false);
    assert_eq!((fresh.builds, fresh.solves, fresh.hits), (800, 800, 0));
    assert_eq!((answer.builds, answer.solves, answer.hits), (215, 215, 585));
    // Check an invalid omitted dependency and a stale receipt fail admission.
    let mut source = initial(n);
    let good = measured(&source, 0);
    let mut bad = good.clone();
    bad.evidence.remove(&Key::Roughness(0));
    assert!(theory(&source, &bad).is_none());
    assert!(change(
        &mut source,
        Key::Roughness(0),
        Some(Value::Milli(1200))
    ));
    assert!(theory(&source, &good).is_none());
}

#[test]
#[ignore = "explicit release-only native measurement of static material scenes"]
fn scaled_material_scene_cost() {
    let n: u32 = std::env::var("MATERIAL_SCALE_N")
        .unwrap_or_else(|_| "1000".into())
        .parse()
        .unwrap();
    assert!(SIZES.contains(&n));
    let mode = match std::env::var("MATERIAL_SCALE_MODE")
        .unwrap_or_else(|_| "fresh".into())
        .as_str()
    {
        "readiness" => Mode::Readiness,
        "fresh" => Mode::Fresh,
        "cached" => Mode::Cached,
        "answer" => Mode::Answer,
        _ => panic!("readiness, fresh, cached or answer"),
    };
    let repeats: usize = std::env::var("MATERIAL_SCALE_REPEATS")
        .unwrap_or_else(|_| "3".into())
        .parse()
        .unwrap();
    assert!((1..=5).contains(&repeats));
    let phases = phases(n);
    let expected = expected(n, &phases);
    let mut samples = Vec::new();
    for _ in 0..repeats {
        samples.push(run(n, mode, &phases, &expected, true).elapsed.as_nanos());
    }
    samples.sort_unstable();
    println!(
        "material_scale_median scenes={} mode={} repeats={} elapsed_ns={}",
        n,
        mode.name(),
        repeats,
        samples[samples.len() / 2]
    );
}

// Separate test-only experiment. The material receipt is rebuilt and fully
// admitted on *every* query, even on an Answer hit. No receipt cache, no
// general-purpose proof store; the query, limits, and scene semantics are fixed.
//
// The full scan has deliberately hostile locality. The other fixed route
// revisits visible neighbourhoods of 256, 1,000 and 4,000 scenes. Both
// contain exactly n queries per phase, independent of capacity.
fn retention_route(n: u32, workload: &str) -> Vec<u32> {
    if workload == "scan" {
        return (0..n).collect();
    }
    assert_eq!(workload, "locality");
    assert_eq!(n, 10_000);
    let mut route = Vec::with_capacity(n as usize);
    for (first, width) in [
        (0, 256),
        (0, 256),
        (1_000, 256),
        (1_000, 256),
        (0, 256),
        (2_000, 1_000),
        (2_000, 1_000),
        (0, 256),
        (5_000, 4_000),
        (5_000, 4_000),
        (2_000, 1_000),
        (0, 256),
    ] {
        route.extend((first..first + width).take(n as usize - route.len()));
        if route.len() == n as usize {
            break;
        }
    }
    assert_eq!(route.len(), n as usize);
    assert!(route.iter().all(|&scene| scene < n));
    route
}

#[test]
#[ignore = "explicit native material Answer-retention Pareto experiment"]
fn bounded_material_answer_retention_cost() {
    const N: u32 = 10_000;
    let capacity: usize = std::env::var("MATERIAL_ANSWER_CAP")
        .unwrap_or_else(|_| "1000".into())
        .parse()
        .unwrap();
    assert!([0, 256, 1_000, 4_000, 10_000].contains(&capacity));
    let workload = std::env::var("MATERIAL_ANSWER_WORKLOAD").unwrap_or_else(|_| "scan".into());
    let repeats: usize = std::env::var("MATERIAL_ANSWER_REPEATS")
        .unwrap_or_else(|_| "3".into())
        .parse()
        .unwrap();
    assert!((1..=5).contains(&repeats));

    let route = retention_route(N, &workload);
    let unique = route.iter().copied().collect::<BTreeSet<_>>().len();
    let phases = phases(N);
    let oracle = expected(N, &phases);
    let queries = phases.len() * route.len();
    assert_eq!(queries, 80_000);
    // Independent V8 preflight for this exact route and phases. These are
    // bookkeeping invariants, not timing or platform-dependent thresholds.
    let wanted_hits = match (workload.as_str(), capacity) {
        ("scan", 0 | 256 | 1_000 | 4_000) => 0,
        ("scan", 10_000) => 59_895,
        ("locality", 0) => 0,
        ("locality", 256) => 4_096,
        ("locality", 1_000) => 14_144,
        ("locality", 4_000) => 53_150,
        ("locality", 10_000) => 71_362,
        _ => unreachable!(),
    };

    // Exact independent readiness replay of the retained hits, not a byte or
    // throughput claim. Certain positive and negative verdicts are evidence;
    // Unsettled is only reuse of an answer, never a proof.
    let wanted_unresolved = match (workload.as_str(), capacity) {
        ("scan", 10_000) => 1,
        ("locality", 4_000 | 10_000) => 3,
        _ => 0,
    };
    let mut samples = Vec::new();
    for repetition in 0..repeats {
        let start = Instant::now();
        let mut source = initial(N);
        // An Answer retains the exact source of its proof; retain it only in
        // this bounded material fixture, keyed by scene with the same query.
        struct Held {
            answer: Answer,
            call: ExactMaterialCall,
            used: u64,
            rows: usize,
        }
        let mut answers: BTreeMap<u32, Held> = BTreeMap::new();
        let mut lru: BTreeSet<(u64, u32)> = BTreeSet::new();
        let setup = start.elapsed();
        let mut elapsed = setup;
        let mut tick = 0u64;
        let mut hits = 0usize;
        let mut proven_hits = 0usize;
        let mut unresolved_hits = 0usize;
        let mut solves = 0usize;
        let mut evictions = 0usize;
        let mut stale = 0usize;
        let mut rows = 0usize;
        let mut peak_rows = 0usize;
        let mut peak_answers = 0usize;

        for (index, phase) in phases.iter().enumerate() {
            let at = Instant::now();
            let changed = phase
                .edits
                .iter()
                .filter(|(key, value)| change(&mut source, *key, value.clone()))
                .count();
            let mutation = at.elapsed();
            let before = (hits, solves, evictions, stale, proven_hits, unresolved_hits);
            let at = Instant::now();
            for &scene in &route {
                // Both capacity zero and nonzero perform precisely these same
                // source reads, full admission replay and Theory construction.
                let receipt = measured(&source, scene);
                assert_eq!(
                    receipt.result, oracle[index][scene as usize],
                    "{}",
                    phase.name
                );
                let (t, ready) = theory(&source, &receipt).unwrap();
                let q = Query {
                    why: vec![ready],
                    repairs: 1,
                    consequences: false,
                };
                if capacity == 0 {
                    solves += 1;
                    let a = t.resolve(&q, Limits::DEFAULT);
                    assert_eq!(a.reasons()[0].lit, ready);
                    check(&a, &t, receipt.result);
                    continue;
                }

                tick = tick.checked_add(1).unwrap();
                let call = ExactMaterialCall::new(scene, q.clone(), Limits::DEFAULT);
                if let Some(held) = answers.get_mut(&scene) {
                    if reusable(&held.answer, &held.call, &call, &t) {
                        // Same fixed query and limits, exact current snapshot.
                        assert_eq!(held.answer.reasons()[0].lit, ready);
                        check(&held.answer, &t, receipt.result);
                        assert_eq!(held.rows, receipt.evidence.len());
                        assert!(lru.remove(&(held.used, scene)));
                        held.used = tick;
                        assert!(lru.insert((tick, scene)));
                        hits += 1;
                        if certified_result(&held.answer) {
                            proven_hits += 1;
                        } else {
                            unresolved_hits += 1;
                        }
                        continue;
                    }
                }
                // Refuse the old exact theory; a changed source may happen
                // to have the same verdict, but it does not make the old
                // proof admissible.
                if let Some(old) = answers.remove(&scene) {
                    assert!(lru.remove(&(old.used, scene)));
                    rows -= old.rows;
                    stale += 1;
                }
                solves += 1;
                let answer = t.resolve(&q, Limits::DEFAULT);
                assert_eq!(answer.reasons()[0].lit, ready);
                check(&answer, &t, receipt.result);
                if answers.len() == capacity {
                    let (used, old_scene) = lru.pop_first().unwrap();
                    let old = answers.remove(&old_scene).unwrap();
                    assert_eq!(old.used, used);
                    rows -= old.rows;
                    evictions += 1;
                }
                let evidence = receipt.evidence.len();
                rows += evidence;
                assert!(
                    answers
                        .insert(
                            scene,
                            Held {
                                answer,
                                call,
                                used: tick,
                                rows: evidence
                            }
                        )
                        .is_none()
                );
                assert!(lru.insert((tick, scene)));
                assert!(answers.len() <= capacity);
                assert_eq!(answers.len(), lru.len());
                peak_answers = peak_answers.max(answers.len());
                peak_rows = peak_rows.max(rows);
            }
            let query = at.elapsed();
            elapsed += mutation + query;
            // Phase reporting is outside operation timing.
            println!(
                "material_retention n={} workload={} cap={} rep={} phase={} updates={} changed={} mutation_ns={} query_ns={} queries={} hits={} proven_hits={} unresolved_hits={} solves={} evictions={} stale={} retained_answers={} retained_evidence_rows={}",
                N,
                workload,
                capacity,
                repetition,
                phase.name,
                phase.edits.len(),
                changed,
                mutation.as_nanos(),
                query.as_nanos(),
                route.len(),
                hits - before.0,
                proven_hits - before.4,
                unresolved_hits - before.5,
                solves - before.1,
                evictions - before.2,
                stale - before.3,
                answers.len(),
                rows
            );
        }
        // Independently check the retained footprint before final destruction.
        assert_eq!(rows, answers.values().map(|a| a.rows).sum::<usize>());
        assert_eq!(answers.len(), lru.len());
        let at = Instant::now();
        drop(lru);
        drop(answers);
        drop(source);
        let destruction = at.elapsed();
        elapsed += destruction;
        assert_eq!(hits + solves, queries);
        assert_eq!(hits, proven_hits + unresolved_hits);
        assert_eq!(hits, wanted_hits);
        assert_eq!(unresolved_hits, wanted_unresolved);
        assert_eq!(proven_hits, wanted_hits - wanted_unresolved);
        assert!(peak_answers <= capacity);
        println!(
            "material_retention_total n={} workload={} cap={} rep={} unique_route={} queries={} elapsed_ns={} setup_ns={} drop_ns={} ns_per_query={:.1} hits={} proven_hits={} unresolved_hits={} solves={} evictions={} stale={} peak_answers={} peak_lru_entries={} peak_evidence_rows={}",
            N,
            workload,
            capacity,
            repetition,
            unique,
            queries,
            elapsed.as_nanos(),
            setup.as_nanos(),
            destruction.as_nanos(),
            elapsed.as_nanos() as f64 / queries as f64,
            hits,
            proven_hits,
            unresolved_hits,
            solves,
            evictions,
            stale,
            peak_answers,
            peak_answers,
            peak_rows
        );
        samples.push(elapsed.as_nanos());
    }
    samples.sort_unstable();
    println!(
        "material_retention_median workload={} cap={} elapsed_ns={} repeats={}",
        workload,
        capacity,
        samples[samples.len() / 2],
        repeats
    );
}

#[test]
fn material_answer_scope_and_stale_mutants() {
    let mut source = initial(100);
    let first = measured(&source, 0);
    let (t, ready) = theory(&source, &first).unwrap();
    let q = Query {
        why: vec![ready],
        repairs: 1,
        consequences: false,
    };
    let scope = ExactMaterialCall::new(0, q.clone(), Limits::DEFAULT);
    let a = t.resolve(&q, Limits::DEFAULT);
    assert!(certified_result(&a));
    let (same, same_ready) = theory(&source, &first).unwrap();
    assert_eq!(ready, same_ready);
    assert!(reusable(&a, &scope, &scope, &same));
    assert_eq!(a, same.resolve(&q, Limits::DEFAULT));
    // Exact Theory alone does not bind Query or limits.
    let other = ExactMaterialCall::new(
        0,
        Query {
            why: vec![!ready],
            ..q.clone()
        },
        Limits::DEFAULT,
    );
    assert!(a.matches_theory(&same));
    assert!(!reusable(&a, &scope, &other, &same));
    let neg = same.resolve(&other.query, other.limits);
    assert_eq!(neg.reasons()[0].verdict, Verdict::RuledOut);
    let quick = ExactMaterialCall::new(0, q.clone(), Limits::QUICK);
    assert!(!reusable(&a, &scope, &quick, &same));
    let mut altered = scope.clone();
    altered.rule_version += 1;
    assert!(!reusable(&a, &scope, &altered, &same));
    altered = scope.clone();
    altered.scene = 1;
    assert!(!reusable(&a, &scope, &altered, &same));

    // Unrelated row = exact same read dependency set and answer.
    assert!(change(
        &mut source,
        Key::Roughness(1),
        Some(Value::Milli(550))
    ));
    let (still, _) = theory(&source, &first).unwrap();
    assert!(reusable(&a, &scope, &scope, &still));
    // Same verdict, different source: never admissible as the old proof.
    assert!(change(
        &mut source,
        Key::Roughness(0),
        Some(Value::Milli(550))
    ));
    let next = measured(&source, 0);
    assert_eq!(next.result, first.result);
    assert!(!a.matches_theory(&theory(&source, &next).unwrap().0));
    assert!(theory(&source, &first).is_none());
    // ABA values restored, revision monotonically advances.
    assert!(change(
        &mut source,
        Key::Roughness(0),
        Some(Value::Milli(450))
    ));
    let restored = measured(&source, 0);
    assert_eq!(restored.result, Readiness::Ready);
    assert_ne!(restored.evidence, first.evidence);
    assert!(!a.matches_theory(&theory(&source, &restored).unwrap().0));
    // Missing row is itself part of exact dependency evidence. Unknown must
    // not be counted as a proof hit; subsequent recreation invalidates it.
    assert!(change(&mut source, Key::Binding(0), None));
    let missing = measured(&source, 0);
    assert_eq!(missing.result, Readiness::Unsettled);
    assert_eq!(full(&source, 0), missing.result);
    let (tm, rm) = theory(&source, &missing).unwrap();
    let am = tm.resolve(
        &Query {
            why: vec![rm],
            ..q.clone()
        },
        Limits::DEFAULT,
    );
    assert!(!certified_result(&am));
    assert!(change(
        &mut source,
        Key::Binding(0),
        Some(Value::Ids(vec![0]))
    ));
    let (recreated, _) = theory(&source, &measured(&source, 0)).unwrap();
    assert!(!am.matches_theory(&recreated));
}
