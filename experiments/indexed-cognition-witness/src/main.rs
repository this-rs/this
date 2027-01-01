//! Synthetic retrieval vs evidence-directed indexed reasoning. Local only.
use obrain_common::types::{NodeId, Value};
use obrain_engine::ObrainDB;
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};
use this_inert_generator::resolve::{self, Theory};
const CASES: usize = 12;
const BUDGET: usize = 4;
#[derive(Clone, Debug, PartialEq, Eq)]
struct Fact {
    id: NodeId,
    role: String,
    case: usize,
    needs: bool,
    state: i64,
    rev: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Yes,
    No,
    Open,
}
fn vi(v: &Value) -> i64 {
    if let Value::Int64(x) = v {
        *x
    } else {
        panic!("integer property: {v:?}")
    }
}
fn vs(v: &Value) -> String {
    if let Value::String(x) = v {
        x.to_string()
    } else {
        panic!("string property: {v:?}")
    }
}
fn nid(v: &Value) -> NodeId {
    NodeId(u64::try_from(vi(v)).unwrap())
}
fn proof(known: Vec<String>, rules: Vec<Json>, query: &str) -> (Verdict, Json) {
    let spec = json!({"known":known,"rules":rules,"why":[query]});
    let (t, q) = Theory::parse(&spec).unwrap();
    let ans = t.resolve(&q, resolve::Limits::DEFAULT).json(&t);
    assert_eq!(ans["known_holds"], true, "{ans}");
    let why = &ans["why"][0];
    let v = match why["verdict"].as_str() {
        Some("follows") => Verdict::Yes,
        Some("ruled_out") => Verdict::No,
        _ => Verdict::Open,
    };
    if v != Verdict::Open {
        assert_eq!(why["proved"], true);
        assert_eq!(why["level"], "certain");
    }
    (v, json!({"theory":spec,"answer":ans}))
}
fn query_fact(db: &ObrainDB, id: NodeId) -> Fact {
    let q = format!(
        "MATCH (f:Fact) WHERE id(f) = {} RETURN id(f), f.role,f.state,f.rev,f.case,f.needs",
        id.0
    );
    let result = db.execute(&q).unwrap();
    assert_eq!(result.rows.len(), 1);
    let r = &result.rows[0];
    Fact {
        id: nid(&r[0]),
        role: vs(&r[1]),
        state: vi(&r[2]),
        rev: vi(&r[3]),
        case: usize::try_from(vi(&r[4])).unwrap(),
        needs: vi(&r[5]) == 1,
    }
}
fn edge(db: &ObrainDB, id: NodeId) -> Option<NodeId> {
    let q = format!(
        "MATCH (f:Fact)-[:REQUIRES]->(d:Fact) WHERE id(f) = {} RETURN id(d)",
        id.0
    );
    let r = db.execute(&q).unwrap();
    assert!(r.rows.len() <= 1);
    r.rows.first().map(|r| nid(&r[0]))
}
fn token(case: usize) -> String {
    format!("routecode{case:02}")
}
fn vec_for(case: usize, weight: f32) -> Vec<f32> {
    let mut a = vec![0.0; CASES + 1];
    a[case] = weight;
    a[CASES] = 1.0 - weight;
    a
}
fn text(db: &ObrainDB, c: usize, k: usize) -> Vec<NodeId> {
    db.hybrid_search(
        "Fact",
        "title",
        "emb",
        &token(c),
        Some(&vec_for(c, 1.0)),
        k,
        None,
    )
    .unwrap()
    .into_iter()
    .map(|r| r.0)
    .collect()
}
fn make(db: &ObrainDB, case: usize, role: &str, state: i64, title: &str, v: f32) -> NodeId {
    db.create_node_with_props(
        &["Fact"],
        [
            ("case", Value::Int64(case as i64)),
            ("role", Value::from(role)),
            (
                "needs",
                Value::Int64(i64::from(["route", "structure", "support"].contains(&role))),
            ),
            ("state", Value::Int64(state)),
            ("rev", Value::Int64(1)),
            ("title", Value::from(title)),
            ("emb", Value::Vector(vec_for(case, v).into())),
        ],
    )
}
struct Fixture {
    checks: Vec<NodeId>,
}
fn fixture(db: &ObrainDB) -> Fixture {
    let mut checks = vec![];
    for c in 0..CASES {
        let t = token(c);
        let root = make(db, c, "route", 1, &t, 1.0);
        let structure = make(db, c, "structure", 1, "wood arch measured", 0.10);
        let support = make(db, c, "support", 1, "stone support observed", 0.10);
        let check = make(
            db,
            c,
            "inspection",
            if c % 3 == 0 { 0 } else { 1 },
            &format!("inspection marker {c}"),
            0.10,
        );
        db.create_edge(root, structure, "REQUIRES");
        db.create_edge(structure, support, "REQUIRES");
        db.create_edge(support, check, "REQUIRES");
        // Relevance decoys, with no evidentiary role. They are inserted identically for both arms.
        for i in 0..3 {
            make(
                db,
                c,
                "advert",
                1,
                &format!("{t} brochure scenic reference {i}"),
                0.92 - i as f32 * 0.02,
            );
        }
        checks.push(check);
    }
    db.create_text_index("Fact", "title").unwrap();
    db.create_vector_index("Fact", "emb", Some(CASES + 1), Some("cosine"), None, None)
        .unwrap();
    Fixture { checks }
}
// Same evaluator on same schema for both arms. Absence of a role is unknown, not false.
fn evaluate(facts: &[Fact], case: usize) -> (Verdict, Json) {
    assert!(facts.len() <= BUDGET);
    let mut known = vec![];
    let mut seen = BTreeSet::new();
    for f in facts {
        if f.case == case
            && ["route", "structure", "support", "inspection"].contains(&f.role.as_str())
        {
            assert!(seen.insert(f.role.clone()));
            if f.state == 1 {
                known.push(f.role.clone())
            } else if f.state == 0 {
                known.push(format!("!{}", f.role));
            }
        }
    }
    let mut rules =
        vec![json!({"if":["route","structure","support","inspection"],"then":["admissible"]})];
    for r in ["route", "structure", "support", "inspection"] {
        rules.push(json!({"if":[format!("!{r}")],"then":["!admissible"]}));
    }
    proof(known, rules, "admissible")
}
// This actually proves the selection predicate on current typed state. Proof does not certify external observations.
fn lens(need_dependency: bool) -> (Verdict, Json) {
    proof(
        vec![if need_dependency {
            "has_dependency".into()
        } else {
            "!has_dependency".into()
        }],
        vec![
            json!({"if":["has_dependency"],"then":["choose_graph"]}),
            json!({"if":["!has_dependency"],"then":["!choose_graph"]}),
        ],
        "choose_graph",
    )
}
fn run_arm(db: &ObrainDB, c: usize, active: bool) -> (Vec<Fact>, usize, Vec<Json>) {
    let mut calls = 1;
    let mut trace = vec![];
    let mut facts: Vec<_> = text(db, c, if active { 1 } else { BUDGET })
        .into_iter()
        .map(|id| query_fact(db, id))
        .collect();
    if active {
        while facts.len() < BUDGET {
            let Some(last) = facts.last() else { break };
            let (choice, receipt) = lens(last.needs);
            trace.push(receipt);
            if choice != Verdict::Yes {
                break;
            }
            calls += 1;
            let Some(next) = edge(db, last.id) else { break };
            assert!(!facts.iter().any(|f| f.id == next));
            facts.push(query_fact(db, next));
        }
    }
    assert!(calls <= BUDGET && facts.len() <= BUDGET);
    (facts, calls, trace)
}
// Independent fixture oracle: no index, no solver. Only used after both arms.
fn expected(c: usize, phase: i64) -> Verdict {
    if phase == 1 {
        if c % 3 == 0 {
            Verdict::No
        } else {
            Verdict::Yes
        }
    } else if c % 3 == 0 {
        Verdict::Yes
    } else if c % 3 == 1 {
        Verdict::No
    } else {
        Verdict::Open
    }
}
fn score(db: &ObrainDB, phase: i64) -> Json {
    let mut counts = BTreeMap::new();
    let mut details = vec![];
    for c in 0..CASES {
        for active in [false, true] {
            let (facts, calls, trace) = run_arm(db, c, active);
            let (v, p) = evaluate(&facts, c);
            let oracle = expected(c, phase);
            if active {
                assert_eq!(v, oracle, "case={c} phase={phase} facts={facts:?}")
            }
            let key = if active { "resolver" } else { "retrieval" };
            let x = counts.entry(key).or_insert([0usize; 5]);
            x[0] += usize::from(v == oracle);
            x[1] += usize::from(v == Verdict::Open);
            x[2] += usize::from(v != Verdict::Open && v != oracle);
            x[3] += facts.len();
            x[4] += calls;
            details.push(json!({"case":c,"arm":key,"verdict":format!("{v:?}"),"oracle":format!("{oracle:?}"),"facts":facts.iter().map(|f|json!([f.id.0,f.role,f.state,f.rev])).collect::<Vec<_>>(),"index_calls":calls,"property_reads":facts.len(),"proof":p,"lens_trace":trace}));
        }
    }
    json!({"counts_correct_open_wrong_records_indexcalls":counts,"detail":details})
}
fn execute() -> Json {
    let td = tempfile::tempdir().unwrap();
    let path = td.path().join("synthetic");
    let db = ObrainDB::open_substrate(&path).unwrap();
    let f = fixture(&db);
    let first = score(&db, 1);
    for c in 0..CASES {
        let id = f.checks[c];
        db.set_node_property(
            id,
            "state",
            Value::Int64(if c % 3 == 0 {
                1
            } else if c % 3 == 1 {
                0
            } else {
                -1
            }),
        );
        db.set_node_property(id, "rev", Value::Int64(2));
        db.set_node_property(id, "title", Value::from(format!("revisionmarker{c:02}")));
    }
    // Verify actual live text index revisions against a rebuilt index (same nodes, same scores).
    let marker = |c| format!("revisionmarker{c:02}");
    let current: Vec<_> = (0..CASES)
        .map(|c| db.text_search("Fact", "title", &marker(c), 1).unwrap())
        .collect();
    for c in 0..CASES {
        assert_eq!(current[c].len(), 1);
        assert_eq!(current[c][0].0, f.checks[c]);
    }
    db.rebuild_text_index("Fact", "title").unwrap();
    for c in 0..CASES {
        assert_eq!(
            current[c],
            db.text_search("Fact", "title", &marker(c), 1).unwrap()
        );
    }
    let second = score(&db, 2);
    drop(db);
    let db = ObrainDB::open_substrate(&path).unwrap();
    let reopened = score(&db, 2);
    assert_eq!(second, reopened);
    json!({"phase1":first,"phase2":second,"reopen_exact":true,"live_text_rebuild_equal":true,"budget":BUDGET,"cases_per_phase":CASES})
}
fn main() {
    println!("{}", execute());
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn indexed_reasoning_revision() {
        let r = execute();
        assert_eq!(r["reopen_exact"], true);
    }
}
