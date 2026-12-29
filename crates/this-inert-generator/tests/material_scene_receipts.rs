//! Test-only consumer POC: static material readiness of rendered scenes.
//! No general proof store, no Obrain writes, no executor.
use std::collections::{BTreeMap, BTreeSet};

use this_inert_generator::resolve::{Level, Limits, Lit, Query, Rule, Theory, Verdict};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Members(u8),
    Binding(u8),
    Roughness(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Ids(Vec<u8>),
    Milli(i32),
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Row {
    revision: u64,
    value: Option<Value>,
}

type Source = BTreeMap<Key, Row>;

fn current(source: &Source, key: Key) -> Row {
    source.get(&key).cloned().unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Readiness {
    Ready,
    Refused,
    Unsettled,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Receipt {
    scene: u8,
    state: Readiness,
    // Snapshot of the complete outgoing lists, including missing rows.
    evidence: BTreeMap<Key, Row>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Omit {
    Nothing,
    Material,
    Membership,
}

fn measured(source: &Source, scene: u8, omit: Omit) -> Receipt {
    let mut evidence = BTreeMap::new();
    let mut read = |key| {
        let row = current(source, key);
        if !(omit == Omit::Material && matches!(key, Key::Roughness(_)))
            && !(omit == Omit::Membership && matches!(key, Key::Members(_)))
        {
            evidence.insert(key, row.clone());
        }
        row.value
    };
    let mut missing = false;
    let mut bad = false;
    match read(Key::Members(scene)) {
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
    Receipt {
        scene,
        state: if bad {
            Readiness::Refused
        } else if missing {
            Readiness::Unsettled
        } else {
            Readiness::Ready
        },
        evidence,
    }
}

// Independently written full material/readiness oracle; no evidence or index.
fn full(source: &Source, scene: u8) -> Readiness {
    let get = |key| source.get(&key).and_then(|row| row.value.as_ref());
    let Some(Value::Ids(objects)) = get(Key::Members(scene)) else {
        return Readiness::Unsettled;
    };
    let mut known = !objects.is_empty();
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
    if known {
        Readiness::Ready
    } else {
        Readiness::Unsettled
    }
}

fn initial() -> Source {
    let mut source = BTreeMap::new();
    for (i, r) in [(0, 180), (1, 450), (2, 700), (3, 900)] {
        for (key, value) in [
            (Key::Members(i), Value::Ids(vec![i])),
            (Key::Binding(i), Value::Ids(vec![i])),
            (Key::Roughness(i), Value::Milli(r)),
        ] {
            source.insert(
                key,
                Row {
                    revision: 0,
                    value: Some(value),
                },
            );
        }
    }
    source
}

struct Cache {
    source: Source,
    memo: BTreeMap<u8, Receipt>,
    reverse: BTreeMap<Key, BTreeSet<u8>>,
    omit: Omit,
    evaluations: usize,
}
impl Cache {
    fn new(omit: Omit) -> Self {
        Self {
            source: initial(),
            memo: BTreeMap::new(),
            reverse: BTreeMap::new(),
            omit,
            evaluations: 0,
        }
    }
    fn evict(&mut self, scene: u8) {
        if let Some(old) = self.memo.remove(&scene) {
            for key in old.evidence.keys() {
                if let Some(scenes) = self.reverse.get_mut(key) {
                    scenes.remove(&scene);
                }
            }
        }
    }
    fn change(&mut self, key: Key, value: Option<Value>) {
        let old = current(&self.source, key);
        if old.value == value {
            return;
        }
        // In this fixture, the only way to alter the owned snapshot.
        self.source.insert(
            key,
            Row {
                revision: old.revision.checked_add(1).unwrap(),
                value,
            },
        );
        let affected = self.reverse.get(&key).cloned().unwrap_or_default();
        for scene in affected {
            self.evict(scene);
        }
    }
    fn get(&mut self, scene: u8) -> Receipt {
        if let Some(receipt) = self.memo.get(&scene) {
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
        let receipt = measured(&self.source, scene, self.omit);
        for key in receipt.evidence.keys() {
            self.reverse.entry(*key).or_default().insert(scene);
        }
        self.memo.insert(scene, receipt.clone());
        receipt
    }
}

// An imported witness is not admitted on revision checks alone. In this
// example replay the small source material check and compare its full footprint.
fn admissible(source: &Source, receipt: &Receipt) -> bool {
    measured(source, receipt.scene, Omit::Nothing) == *receipt
}

// The resolve API caps a claim name at 64 characters. Use an injective compact
// encoding for this bounded fixture (one typed key, revision, and exact value).
fn row_name(key: Key, row: &Row) -> String {
    let key = match key {
        Key::Members(id) => format!("s{id}"),
        Key::Binding(id) => format!("o{id}"),
        Key::Roughness(id) => format!("m{id}"),
    };
    let value = match &row.value {
        None => "none".to_owned(),
        Some(Value::Milli(r)) => format!("v{r}"),
        Some(Value::Ids(ids)) => format!(
            "l{}",
            ids.iter().map(u8::to_string).collect::<Vec<_>>().join(".")
        ),
    };
    format!("measured:{key}:{}:{value}", row.revision)
}

// Existing This resolve API: the static, re-admitted evidence may be stated,
// with a firm rule for this one rendering check. Never turn Unsettled into Known.
fn theory(source: &Source, receipt: &Receipt) -> Option<(Theory, Lit)> {
    if !admissible(source, receipt) {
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
    match receipt.state {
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

fn edits() -> Vec<(Key, Option<Value>)> {
    use Key::*;
    vec![
        (Roughness(0), Some(Value::Milli(1200))),
        (Roughness(0), Some(Value::Milli(180))),
        (Roughness(1), Some(Value::Milli(-1))),
        (Roughness(1), Some(Value::Milli(450))),
        (Roughness(1), None),
        (Roughness(1), Some(Value::Milli(700))),
        (Binding(0), Some(Value::Ids(vec![]))),
        (Binding(0), Some(Value::Ids(vec![0]))),
        (Binding(0), Some(Value::Ids(vec![0, 1]))),
        (Binding(0), Some(Value::Ids(vec![1]))),
        (Members(0), Some(Value::Ids(vec![0, 1]))),
        (Members(0), Some(Value::Ids(vec![0]))),
        (Members(0), Some(Value::Ids(vec![]))),
        (Members(1), Some(Value::Ids(vec![1, 0]))),
        (Members(1), Some(Value::Ids(vec![1]))),
        (Binding(1), Some(Value::Ids(vec![2]))),
        (Binding(1), Some(Value::Ids(vec![1]))),
    ]
}

#[test]
fn material_scene_updates_match_full_recalculation() {
    let edits = edits();
    let mut checked = 0;
    let mut real_recomputations = 0;
    for a in &edits {
        for b in &edits {
            let mut good = Cache::new(Omit::Nothing);
            for s in 0..4 {
                good.get(s);
            }
            let before = good.evaluations;
            for (key, value) in [a, b] {
                good.change(*key, value.clone());
                for scene in 0..4 {
                    let receipt = good.get(scene);
                    assert_eq!(receipt.state, full(&good.source, scene));
                    assert!(admissible(&good.source, &receipt));
                    checked += 1;
                }
            }
            real_recomputations += good.evaluations - before;
        }
    }
    assert_eq!(checked, 2312);
    assert_eq!(real_recomputations, 375);
}

#[test]
fn material_scene_proof_rejects_stale_or_incomplete_witnesses() {
    let mut cache = Cache::new(Omit::Nothing);
    let initial = cache.get(0);
    let (t, ready) = theory(&cache.source, &initial).unwrap();
    let answer = t.resolve(
        &Query {
            why: vec![ready],
            repairs: 1,
            consequences: false,
        },
        Limits::DEFAULT,
    );
    let reason = &answer.reasons()[0];
    assert_eq!(reason.verdict, Verdict::Follows);
    assert_eq!(reason.level, Some(Level::Certain));
    assert!(reason.proof.is_some());
    let (again, _) = theory(&cache.source, &initial).unwrap();
    assert!(answer.matches_theory(&again));

    cache.change(Key::Roughness(1), Some(Value::Milli(1200)));
    cache.change(Key::Members(0), Some(Value::Ids(vec![0, 1])));
    assert!(!admissible(&cache.source, &initial));
    assert!(theory(&cache.source, &initial).is_none());
    let refused = cache.get(0);
    assert_eq!(refused.state, Readiness::Refused);
    let (changed, ready) = theory(&cache.source, &refused).unwrap();
    assert!(!answer.matches_theory(&changed));
    let refused_answer = changed.resolve(
        &Query {
            why: vec![ready],
            repairs: 1,
            consequences: false,
        },
        Limits::DEFAULT,
    );
    let reason = &refused_answer.reasons()[0];
    assert_eq!(reason.verdict, Verdict::RuledOut);
    assert!(reason.proof.is_some());
    cache.change(Key::Binding(1), Some(Value::Ids(vec![])));
    let missing = cache.get(0);
    assert_eq!(missing.state, Readiness::Unsettled);
    let (open, ready) = theory(&cache.source, &missing).unwrap();
    let open_answer = open.resolve(
        &Query {
            why: vec![ready],
            repairs: 1,
            consequences: false,
        },
        Limits::DEFAULT,
    );
    assert!(!matches!(
        open_answer.reasons()[0].verdict,
        Verdict::Follows | Verdict::RuledOut
    ));

    for omit in [Omit::Material, Omit::Membership] {
        let forged = measured(&cache.source, 0, omit);
        assert!(!admissible(&cache.source, &forged));
        assert!(theory(&cache.source, &forged).is_none());
    }
}

#[test]
fn material_scene_mutants_are_detected_by_independent_oracle() {
    let edits = edits();
    for (omit, wanted) in [(Omit::Material, 133), (Omit::Membership, 52)] {
        let mut mismatches = 0;
        for a in &edits {
            for b in &edits {
                let mut mutant = Cache::new(omit);
                for scene in 0..4 {
                    mutant.get(scene);
                }
                for (key, value) in [a, b] {
                    mutant.change(*key, value.clone());
                    for scene in 0..4 {
                        if mutant.get(scene).state != full(&mutant.source, scene) {
                            mismatches += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(mismatches, wanted);
    }
}

// Opt-in, bounded native benchmark on the exact 17x17 static material fixture.
// RSS: run the compiled test executable in a new process per mode with OS time.
#[test]
#[ignore = "release-only material consumer cost witness"]
fn material_scene_full_cost() {
    use std::{
        hint::black_box,
        time::{Duration, Instant},
    };
    use this_inert_generator::resolve::Answer;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Mode {
        Readiness,
        Fresh,
        Cached,
        Answer,
    }
    let mode_name = std::env::var("MATERIAL_SCENE_MODE").unwrap_or_else(|_| "fresh".into());
    let mode = match mode_name.as_str() {
        "readiness" => Mode::Readiness,
        "fresh" => Mode::Fresh,
        "cached" => Mode::Cached,
        "answer" => Mode::Answer,
        _ => panic!("readiness, fresh, cached, or answer"),
    };
    let repeats: usize = std::env::var("MATERIAL_SCENE_REPEATS")
        .map_or(Ok(3), |s| s.parse())
        .unwrap();
    assert!((1..=5).contains(&repeats));
    // Generate the independent oracle once, outside measurements, retaining
    // initial queries as well as all post-edit queries.
    let edits = edits();
    let plain_change = |source: &mut Source, key: Key, value: Option<Value>| {
        let old = current(source, key);
        if old.value != value {
            source.insert(
                key,
                Row {
                    revision: old.revision.checked_add(1).unwrap(),
                    value,
                },
            );
        }
    };
    let expected = {
        let mut states = Vec::new();
        for a in &edits {
            for b in &edits {
                let mut source = initial();
                states.extend((0..4).map(|scene| full(&source, scene)));
                for (key, value) in [a, b] {
                    plain_change(&mut source, *key, value.clone());
                    states.extend((0..4).map(|scene| full(&source, scene)));
                }
            }
        }
        states
    };
    assert_eq!(expected.len(), 3468);

    // Every actual native answer must satisfy the exact same check.
    let check = |answer: &Answer, t: &Theory, state: Readiness| {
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
            Readiness::Unsettled => {
                assert!(!matches!(
                    reason.verdict,
                    Verdict::Follows | Verdict::RuledOut
                ));
            }
        }
        black_box(reason);
    };

    // Distinct storage for the two paths. The fresh arm does not pay an
    // otherwise unused cache or index construction.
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
        fn receipt(&mut self, scene: u8) -> Receipt {
            match self {
                Self::Plain(s) => measured(s, scene, Omit::Nothing),
                Self::Cached(c) => c.get(scene),
            }
        }
    }
    let mut time_samples = Vec::new();
    for repetition in 0..repeats {
        let mut states = Vec::with_capacity(expected.len());
        let mut receipt_builds = 0usize;
        let mut solves = 0usize;
        let mut answer_hits = 0usize;
        let mut initialization = Duration::ZERO;
        let mut post_edits = Duration::ZERO;
        let mut mutation = Duration::ZERO;
        let elapsed = {
            let mut query = |store: &mut Store, scene: u8, answers: &mut BTreeMap<u8, Answer>| {
                if mode == Mode::Readiness {
                    states.push(black_box(full(store.source(), scene)));
                    return;
                }
                let receipt = store.receipt(scene);
                if mode == Mode::Fresh {
                    receipt_builds += 1;
                }
                // Same full admission replay + theory construction in all receipt arms.
                let (t, ready) = theory(store.source(), &receipt).unwrap();
                let q = Query {
                    why: vec![ready],
                    repairs: 1,
                    consequences: false,
                };
                if mode == Mode::Answer {
                    // Test-only local answer reuse for this fixed material query and limits.
                    // Recheck the exact theory; never use positional IDs from another source.
                    if answers.get(&scene).is_some_and(|a| a.matches_theory(&t)) {
                        answer_hits += 1;
                    } else {
                        solves += 1;
                        answers.insert(scene, t.resolve(&q, Limits::DEFAULT));
                    }
                    check(&answers[&scene], &t, receipt.state);
                } else {
                    solves += 1;
                    let answer = t.resolve(&q, Limits::DEFAULT);
                    check(&answer, &t, receipt.state);
                }
                states.push(black_box(receipt.state));
            };
            let start = Instant::now();
            for a in &edits {
                for b in &edits {
                    let init = Instant::now();
                    let mut store = if matches!(mode, Mode::Cached | Mode::Answer) {
                        Store::Cached(Cache::new(Omit::Nothing))
                    } else {
                        Store::Plain(initial())
                    };
                    let mut answers = BTreeMap::new();
                    for scene in 0..4 {
                        query(&mut store, scene, &mut answers);
                    }
                    initialization += init.elapsed();
                    let update = Instant::now();
                    for (key, value) in [a, b] {
                        let change_at = Instant::now();
                        match &mut store {
                            Store::Plain(s) => plain_change(s, *key, value.clone()),
                            Store::Cached(c) => c.change(*key, value.clone()),
                        }
                        mutation += change_at.elapsed();
                        for scene in 0..4 {
                            query(&mut store, scene, &mut answers);
                        }
                    }
                    post_edits += update.elapsed();
                    // Actual total includes all source/cache/answer destruction.
                    drop(answers);
                    drop(store);
                }
            }
            start.elapsed()
        };
        assert_eq!(states, expected);
        // Separate untimed bookkeeping diagnostic (avoids charging the cache
        // for inspection). The answer arm retains at most four Answer values.
        let mut peak = [0usize; 5];
        if matches!(mode, Mode::Cached | Mode::Answer) {
            receipt_builds = 0;
            let mut inspect = |c: &Cache| {
                let counts = [
                    c.memo.len(),
                    c.memo.values().map(|r| r.evidence.len()).sum(),
                    c.reverse.len(),
                    c.reverse.values().map(BTreeSet::len).sum(),
                    if mode == Mode::Answer { 4 } else { 0 },
                ];
                for (p, n) in peak.iter_mut().zip(counts) {
                    *p = (*p).max(n);
                }
            };
            for a in &edits {
                for b in &edits {
                    let mut c = Cache::new(Omit::Nothing);
                    for scene in 0..4 {
                        c.get(scene);
                        inspect(&c);
                    }
                    for (key, value) in [a, b] {
                        c.change(*key, value.clone());
                        for scene in 0..4 {
                            c.get(scene);
                            inspect(&c);
                        }
                    }
                    receipt_builds += c.evaluations;
                }
            }
            assert_eq!(receipt_builds, 1531);
        }
        assert_eq!(
            solves + answer_hits,
            if mode == Mode::Readiness {
                0
            } else {
                expected.len()
            }
        );
        println!(
            "material_cost mode={} repeat={} queries={} source_scenarios=289 updates=578 elapsed_ns={} init_ns={} post_edit_ns={} mutation_ns={} ns_per_query={:.1} receipt_builds={} native_resolves={} answer_hits={} peak_receipts={} peak_evidence_rows={} peak_reverse_keys={} peak_reverse_memberships={} peak_answers={}",
            mode_name,
            repetition,
            expected.len(),
            elapsed.as_nanos(),
            initialization.as_nanos(),
            post_edits.as_nanos(),
            mutation.as_nanos(),
            elapsed.as_nanos() as f64 / expected.len() as f64,
            receipt_builds,
            solves,
            answer_hits,
            peak[0],
            peak[1],
            peak[2],
            peak[3],
            peak[4]
        );
        time_samples.push(elapsed.as_nanos());
    }
    time_samples.sort_unstable();
    println!(
        "material_cost_median mode={} elapsed_ns={} repeats={}",
        mode_name,
        time_samples[time_samples.len() / 2],
        repeats
    );
}
