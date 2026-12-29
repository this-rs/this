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
