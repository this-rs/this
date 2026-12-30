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
                change(&mut s, *k, v.clone());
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
