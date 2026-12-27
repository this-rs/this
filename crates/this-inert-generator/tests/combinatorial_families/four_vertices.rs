//! Exhaust all 64 simple labelled graphs on a,b,c,d. A checked list of
//! distinct valid objects cannot overcount. Equality with the independent
//! global double count then excludes an omission on any individual graph.
use super::{BTreeSet, Problem, Value, json};

const V: [&str; 4] = ["a", "b", "c", "d"];
const PAIRS: [(usize, usize); 6] = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];
const EDGES: [&str; 6] = ["e_ab", "e_ac", "e_ad", "e_bc", "e_bd", "e_cd"];
const PLACES: [&str; 4] = ["v_a", "v_b", "v_c", "v_d"];

// Every problem here is Boolean and has at most 16 solutions.
fn lists(mut request: Value, facts: &[&str]) -> BTreeSet<BTreeSet<String>> {
    request["solutions"] = json!(20);
    let p = Problem::parse(&request).unwrap();
    let a = p.solve();
    let r = a.json(&p);
    let mut witnesses = BTreeSet::new();
    for s in r["solutions"].as_array().unwrap() {
        assert_eq!(s["choices"], json!({}));
        assert!(s.get("numbers").is_none());
        let names = |field: &str| serde_json::from_value::<Vec<String>>(s[field].clone()).unwrap();
        let on = names("true");
        let off = names("false");
        assert_eq!(on.len() + off.len(), facts.len());
        let all: BTreeSet<_> = on.iter().chain(&off).map(String::as_str).collect();
        assert_eq!(all, facts.iter().copied().collect());
        assert!(
            witnesses.insert(on.into_iter().collect()),
            "duplicate for {request}"
        );
    }
    assert_eq!(a.solutions(), witnesses.len());
    let proof = if witnesses.is_empty() {
        assert!(a.impossible(), "{request} {r}");
        &r["conflicting"]
    } else {
        assert!(a.solved(), "{request} {r}");
        &r["no_other"]
    };
    assert_eq!(proof["proved"], true, "{request} {r}");
    assert!(proof["by"].as_str().is_some_and(|s| !s.trim().is_empty()));
    assert!(proof.get("cost_at_most").is_none() && proof.get("differ").is_none());
    witnesses
}

#[test]
fn trees_matchings_and_proper_two_colorings_on_every_four_vertex_graph() {
    let links = PAIRS.map(|(i, j)| [V[i], V[j]]);
    let mut totals = [0usize; 3];
    for graph in 0u8..64 {
        let present = |i: usize| graph & (1 << i) != 0;
        let mut edges = Vec::new();
        let mut colors = vec![json!({"at_least":0,"of":V})]; // Include isolated vertices.
        for (i, [u, v]) in links.iter().enumerate() {
            if present(i) {
                colors.push(json!({"odd":[u,v]}));
            } else {
                edges.push(json!({"all":[format!("!{}",EDGES[i])]}));
            }
        }
        let mut trees = edges.clone();
        trees.extend([
            json!({"all":PLACES}),
            json!({"connected":"g","places":"v_{p}","links":"e_{a}{b}"}),
            json!({"exactly":3,"of":EDGES}),
        ]);
        let req = json!({"maps":{"g":{"links":links}},"constraints":trees});
        let tree_facts = [PLACES.as_slice(), EDGES.as_slice()].concat();
        for on in lists(req, &tree_facts) {
            assert!(PLACES.iter().all(|v| on.contains(*v)));
            assert_eq!(on.len(), 7);
            // Three edges on four vertices can only disconnect by isolating a vertex.
            let mut covered = [false; 4];
            for (i, (a, b)) in PAIRS.iter().copied().enumerate() {
                if on.contains(EDGES[i]) {
                    assert!(present(i));
                    covered[a] = true;
                    covered[b] = true;
                }
            }
            assert!(covered.into_iter().all(|x| x));
            totals[0] += 1;
        }
        for vertex in 0..4 {
            let incident: Vec<_> = PAIRS
                .iter()
                .enumerate()
                .filter(|&(_, &(a, b))| a == vertex || b == vertex)
                .map(|(i, _)| EDGES[i])
                .collect();
            edges.push(json!({"at_most":1,"of":incident}));
        }
        for on in lists(json!({"constraints":edges}), &EDGES) {
            let mut vertices = BTreeSet::new();
            for (i, (a, b)) in PAIRS.iter().copied().enumerate() {
                if on.contains(EDGES[i]) {
                    assert!(present(i) && vertices.insert(a) && vertices.insert(b));
                }
            }
            totals[1] += 1;
        }
        for on in lists(json!({"constraints":colors}), &V) {
            for (i, [u, v]) in links.iter().enumerate() {
                if present(i) {
                    assert_ne!(on.contains(*u), on.contains(*v));
                }
            }
            totals[2] += 1;
        }
    }
    // Four choices of centre for a star and 4!/2 labelled paths.
    // The remaining three edges are free in each host graph.
    assert_eq!(totals[0], (4 + 12) * 8);
    // Empty, singleton and perfect matchings leave 6, 5 and 4 edges free.
    assert_eq!(totals[1], 64 + 6 * 32 + 3 * 16);
    // Constant, 1:3 and 2:2 labelled colorings allow 0, 3 and 4 crossing edges.
    assert_eq!(totals[2], 2 + 8 * 8 + 6 * 16);
}
