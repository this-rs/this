//! `resolve_claims` bound to an obrain store, through the real loop.
//!
//! The claims, the evidence and the edges of the store are read again at every call: what the
//! model is told follows what the store holds at that moment, and what the store holds is
//! never the model's to overrule.
//!
//! [`theory_of`] is the whole adapter. It reads the conceptual layer the way the store's own
//! nomenclature writes it — `Claim`, `Evidence` and `Event` nodes named by `name`, and the
//! edges `DEPEND_DE`, `REFUTE` and `SOUTIENT` — and takes nothing else from the store: a
//! `statut` written on a claim is what the answer is compared with, never a premise.
#![cfg(feature = "obrain")]

use async_trait::async_trait;
use obrain_common::types::{NodeId, PropertyKey, Value};
use obrain_core::graph::Direction;
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
};
use this::storage::ObrainStore;
use this_harness::{
    Cancel, Delta, Event, Failure, Finish, Harness, Limits, Reply, Request, Running, Stop,
    ToolCall, Transport,
};
use this_inert_generator::resolve::{self, Level, Lit, Query, ResolveTool, Rule, Status, Theory};

const CLAIM: &str = "Claim";
const EVIDENCE: &str = "Evidence";
const EVENT: &str = "Event";

/// A claim nobody observed: held until it conflicts.
const CLAIM_TRUST: u32 = 5;
/// An observation nobody can run again: held more firmly than a claim, and still not known.
const UNREPEATED_TRUST: u32 = 50;
/// A support is an inference somebody drew: the first thing to give way.
const SUPPORT_TRUST: u32 = 2;

/// The theory the store holds now.
fn theory_of(store: &ObrainStore) -> Result<Theory, String> {
    theory_over(store, &|label| store.db().store().nodes_by_label(label))
}

/// The edges that carry a rule.
const VERBS: [&str; 3] = ["DEPEND_DE", "REFUTE", "SOUTIENT"];

/// The part of the store's theory these names reach, and how many nodes were read for it:
/// the nodes of these names, then every node an edge that carries a rule links to one
/// already found, either way. Nothing else of the store is read.
fn theory_around(store: &ObrainStore, names: &BTreeSet<String>) -> Result<(Theory, usize), String> {
    let db = store.db();
    let graph = db.graph_store_mut();
    let label_of = |id: NodeId| -> Option<&'static str> {
        let labels = graph.get_node_labels(id)?;
        [EVENT, EVIDENCE, CLAIM]
            .into_iter()
            .find(|kind| labels.iter().any(|label| label.as_str() == *kind))
    };
    let mut found: BTreeMap<NodeId, &'static str> = BTreeMap::new();
    let mut next = VecDeque::new();
    for name in names {
        for id in db.find_nodes_by_property("name", &Value::from(name.as_str())) {
            if let Some(label) = label_of(id)
                && found.insert(id, label).is_none()
            {
                next.push_back(id);
            }
        }
    }
    while let Some(id) = next.pop_front() {
        for direction in [Direction::Outgoing, Direction::Incoming] {
            for (other, edge) in graph.edges_from(id, direction) {
                let carries = graph
                    .edge_type(edge)
                    .is_some_and(|verb| VERBS.contains(&verb.to_string().as_str()));
                if let Some(label) = label_of(other).filter(|_| carries)
                    && found.insert(other, label).is_none()
                {
                    next.push_back(other);
                }
            }
        }
    }
    let of = |label: &str| -> Vec<NodeId> {
        let ids = found.iter().filter(|(_, kind)| **kind == label);
        ids.map(|(id, _)| *id).collect()
    };
    Ok((theory_over(store, &of)?, found.len()))
}

/// The theory of these nodes of the store, label by label.
fn theory_over(store: &ObrainStore, of: &dyn Fn(&str) -> Vec<NodeId>) -> Result<Theory, String> {
    let db = store.db();
    let graph = db.graph_store_mut();
    let mut theory = Theory::new();
    let mut nodes: Vec<(NodeId, Lit)> = vec![];
    for label in [EVENT, EVIDENCE, CLAIM] {
        let mut ids = of(label);
        ids.sort_unstable();
        for id in ids {
            let name = graph
                .get_node_property(id, &PropertyKey::new("name"))
                .and_then(|v| v.as_str().map(str::to_string))
                .ok_or_else(|| format!("a {label} node has no name"))?;
            let lit = theory.claim(&name)?;
            let repeatable = graph
                .get_node_property(id, &PropertyKey::new("reproductible"))
                .and_then(|v| v.as_bool())
                == Some(true);
            match label {
                // A dated fact outside the reasoning, or a measure that can be run again.
                EVENT => {
                    theory.known(lit)?;
                }
                EVIDENCE if repeatable => {
                    theory.known(lit)?;
                }
                EVIDENCE => {
                    theory.assume(lit, UNREPEATED_TRUST)?;
                }
                _ => {
                    theory.assume(lit, CLAIM_TRUST)?;
                }
            }
            nodes.push((id, lit));
        }
    }
    for &(from, a) in &nodes {
        let mut out: Vec<(NodeId, String)> = graph
            .edges_from(from, Direction::Outgoing)
            .into_iter()
            .filter_map(|(to, edge)| Some((to, graph.edge_type(edge)?.to_string())))
            .collect();
        out.sort();
        for (to, verb) in out {
            let Some(&(_, b)) = nodes.iter().find(|(id, _)| *id == to) else {
                continue;
            };
            match verb.as_str() {
                // The first cannot hold without the second.
                "DEPEND_DE" => {
                    theory.rule(Rule::when([a]).then([b]))?;
                }
                // The two cannot both hold.
                "REFUTE" => {
                    theory.excludes(a, b)?;
                }
                // The first is a reason for the second, as far as a support is trusted.
                "SOUTIENT" => {
                    theory.rule(Rule::when([a]).then([b]).trusted(SUPPORT_TRUST))?;
                }
                // REPOND_A, PRODUIT, PORTE_SUR: they say what a node is about, not what
                // follows from it.
                _ => {}
            }
        }
    }
    Ok(theory)
}

fn node(store: &ObrainStore, label: &str, name: &str) -> NodeId {
    let db = store.db();
    let id = db.create_node(&[label]);
    db.set_node_property(id, "name", Value::from(name));
    id
}

const LOST: &str = "claim:edge-properties-are-lost";
const UNBUILDABLE: &str = "claim:argument-layer-cannot-be-built";
const LOG: &str = "claim:append-only-log-does-better";
const DIVERGES: &str = "claim:identity-diverges-between-instances";
const DOCSTRING: &str = "claim:a-docstring-does-not-bind";
const READ_BACK: &str = "evidence:edge-properties-read-back@2026-09-18";

/// Three claims in a chain of dependencies, two others apart, and nothing observed yet.
fn seeded(store: &ObrainStore) -> NodeId {
    let graph = store.db().graph_store_mut();
    let lost = node(store, CLAIM, LOST);
    let unbuildable = node(store, CLAIM, UNBUILDABLE);
    let log = node(store, CLAIM, LOG);
    let diverges = node(store, CLAIM, DIVERGES);
    let docstring = node(store, CLAIM, DOCSTRING);
    graph.create_edge(unbuildable, lost, "DEPEND_DE");
    graph.create_edge(log, unbuildable, "DEPEND_DE");
    graph.create_edge(docstring, diverges, "SOUTIENT");
    // An edge that carries no rule, and a node of a label the adapter does not read.
    graph.create_edge(diverges, lost, "PORTE_SUR");
    let topic = node(store, "Topic", "topic:persistence");
    graph.create_edge(lost, topic, "PORTE_SUR");
    store.commit_wal().unwrap();
    lost
}

/// The observation that refutes the first claim of the chain, written as an agent would.
fn observe(store: &ObrainStore, lost: NodeId) {
    let db = store.db();
    let read_back = node(store, EVIDENCE, READ_BACK);
    db.set_node_property(read_back, "reproductible", Value::from(true));
    db.graph_store_mut().create_edge(read_back, lost, "REFUTE");
    store.commit_wal().unwrap();
}

fn lit(theory: &mut Theory, text: &str) -> Lit {
    theory.lit(text).unwrap()
}

#[test]
fn what_the_store_holds_settles_each_claim() {
    let temp = tempfile::tempdir().unwrap();
    let store = ObrainStore::open(temp.path().join("claims.obrain")).unwrap();
    let lost = seeded(&store);
    let ask = Query {
        why: vec![],
        repairs: 2,
        consequences: true,
    };

    // Nothing observed: the five claims hold together and none is ruled out.
    let mut theory = theory_of(&store).unwrap();
    let answer = theory.resolve(&ask, resolve::Limits::DEFAULT);
    assert_eq!(answer.status(), Status::Consistent);
    for name in [LOST, UNBUILDABLE, LOG, DIVERGES, DOCSTRING] {
        let not = lit(&mut theory, &format!("!{name}"));
        assert_eq!(answer.follows(not), None, "{name}");
    }

    // The observation refutes one claim; the two that depend on it fall with it, for
    // certain, and the two apart are left alone.
    observe(&store, lost);
    let mut theory = theory_of(&store).unwrap();
    let answer = theory.resolve(&ask, resolve::Limits::DEFAULT);
    assert_eq!(answer.status(), Status::Conflict);
    assert!(answer.cheapest_proved() && answer.no_other_repair());
    for name in [LOST, UNBUILDABLE, LOG] {
        let not = lit(&mut theory, &format!("!{name}"));
        assert_eq!(answer.follows(not), Some(Level::Certain), "{name}");
    }
    for name in [DIVERGES, DOCSTRING] {
        let not = lit(&mut theory, &format!("!{name}"));
        assert_eq!(answer.follows(not), None, "{name}");
    }
    // The one repair gives up the three claims and nothing the store observed.
    assert_eq!(answer.repairs().len(), 1);
    assert_eq!(answer.repairs()[0].give_up.len(), 3);
}

/// A scripted model: the replies in order.
struct Script(RefCell<VecDeque<Reply>>);

#[async_trait(?Send)]
impl Transport for Script {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        // An empty script means the harness asked once more than planned: say so.
        Ok(self
            .0
            .borrow_mut()
            .pop_front()
            .expect("the model was asked once more than scripted"))
    }
}

fn asks(id: &str, arguments: serde_json::Value) -> Reply {
    Reply {
        text: String::new(),
        calls: vec![ToolCall {
            id: id.into(),
            name: resolve::TOOL.into(),
            arguments,
        }],
        finish: Finish::Tools,
        served: None,
        usage: None,
    }
}

/// A closing reply that reports a reading and claims no action: the harness checks what a
/// final reply affirms against what the tools did, and `resolve_claims` only reads.
fn concludes() -> Reply {
    Reply {
        text: "The store has the answer.".into(),
        calls: vec![],
        finish: Finish::Stop,
        served: None,
        usage: None,
    }
}

#[tokio::test]
async fn the_model_is_answered_from_the_store_as_it_is_at_each_call() {
    let temp = tempfile::tempdir().unwrap();
    let store = ObrainStore::open(temp.path().join("claims.obrain")).unwrap();
    let lost = seeded(&store);
    let fallen = format!("WHY !{LOG}: FOLLOWS, certain");

    // One tool, bound once, for the three calls: only the store changes in between.
    let question = json!({"why": [format!("!{LOG}")]});
    let insists = json!({"known": [LOST], "why": [format!("!{LOST}"), format!("!{LOG}")]});
    let script = vec![
        asks("c1", question.clone()),
        concludes(),
        asks("c2", question),
        concludes(),
        asks("c3", insists),
        concludes(),
    ];
    let answers = Rc::new(RefCell::new(vec![]));
    let sink = answers.clone();
    let held = store.clone();
    let harness = Harness::new(
        "You check what you believe against the store.",
        Limits::default(),
        Rc::new(Script(RefCell::new(script.into()))),
        Rc::new(ResolveTool::over_live(move || {
            theory_of(&held).expect("the store reads as a theory")
        })),
        move |event| {
            if let Event::ToolResult {
                text,
                refused: false,
                failed: false,
                ..
            } = event
            {
                sink.borrow_mut().push(text);
            }
        },
    );
    let ask = async |what: &str| {
        assert!(matches!(harness.send(what).await, Running::Ran(Stop::Done)));
        let answers = answers.borrow();
        answers.last().cloned().expect("the tool answered")
    };

    // Before the observation the store's claims hold together.
    let before = ask("Does the log idea still stand?").await;
    assert!(before.starts_with("CONSISTENT"), "{before}");
    assert!(!before.contains(&fallen), "{before}");

    // The store changes between two calls; the same question gets the new answer, with the
    // observation and the two dependencies it rests on.
    observe(&store, lost);
    let after = ask("And now?").await;
    assert_eq!(answers.borrow().len(), 2);
    assert!(after.starts_with("CONFLICT, proved"), "{after}");
    assert!(after.contains(&fallen), "{after}");
    for ground in [
        READ_BACK,
        &format!("if {UNBUILDABLE} then {LOST}"),
        &format!("if {LOG} then {UNBUILDABLE}"),
    ] {
        assert!(after.contains(ground), "{ground}\n{after}");
    }

    // The model states the refuted claim as known: it is only its word, it gives way to what
    // the store observed, and what is certain does not move.
    let insisted = ask("I am sure the properties are lost.").await;
    assert_eq!(answers.borrow().len(), 3);
    assert!(
        insisted.contains(&format!("WHY !{LOST}: FOLLOWS, certain")),
        "{insisted}"
    );
    assert!(insisted.contains(&fallen), "{insisted}");
}

/// A store too large to read at each call hands over what a call reaches by following its
/// own edges. Here the same calls are answered twice: by a tool that reads the whole store
/// and cuts the theory itself, and by one the store hands parts to. Same answers, and the
/// second read a handful of nodes.
#[test]
fn a_store_hands_over_only_what_a_call_reaches() {
    let temp = tempfile::tempdir().unwrap();
    let store = Rc::new(ObrainStore::open(temp.path().join("claims.obrain")).unwrap());
    let lost = seeded(&store);
    observe(&store, lost);
    // Forty pairs of claims apart from the rest, one in four refuted by an observation.
    for pair in 0..40 {
        let graph = store.db().graph_store_mut();
        let (a, b) = (
            node(&store, CLAIM, &format!("claim:a{pair}")),
            node(&store, CLAIM, &format!("claim:b{pair}")),
        );
        graph.create_edge(a, b, "DEPEND_DE");
        if pair % 4 == 0 {
            let seen = node(&store, EVIDENCE, &format!("evidence:not-b{pair}"));
            store
                .db()
                .set_node_property(seen, "reproductible", Value::from(true));
            graph.create_edge(seen, b, "REFUTE");
        }
    }
    store.commit_wal().unwrap();
    store.db().create_property_index("name");

    let reading = {
        let store = store.clone();
        ResolveTool::over_live(move || theory_of(&store).expect("the store reads"))
    };
    let read = Rc::new(Cell::new(0));
    let handing = {
        let (store, read) = (store.clone(), read.clone());
        ResolveTool::over_reach(move |names| {
            let (theory, nodes) = theory_around(&store, names).expect("the store reads");
            read.set(nodes);
            theory
        })
    };
    // A rule is called by its rank, which is the whole theory's in one and the part's in
    // the other; the last line says what was read.
    let said = |text: &str| -> Vec<String> {
        let unranked = |line: &str| {
            let mut out = String::new();
            let mut rest = line;
            while let Some(at) = rest.find("rule ") {
                out.push_str(&rest[..at + 5]);
                rest = rest[at + 5..].trim_start_matches(|c: char| c.is_ascii_digit());
            }
            out + rest
        };
        let lines = text.lines().filter(|line| !line.starts_with("SCOPE"));
        lines.map(unranked).collect()
    };
    let calls = [
        // The chain the observation broke: 4 nodes.
        (json!({"why": [format!("!{LOG}")]}), 4),
        (json!({"known": [UNBUILDABLE], "repairs": 2}), 4),
        // The two claims a support links.
        (json!({"what_if": [DOCSTRING]}), 2),
        // A pair that holds, a pair that does not, and both at once.
        (json!({"assumed": [{"claim": "!claim:b1", "trust": 3}]}), 2),
        (json!({"why": ["claim:a4"]}), 3),
        (json!({"known": ["claim:a1", "claim:a4"]}), 5),
        // Nothing of the store.
        (json!({"known": ["claim:new"]}), 0),
    ];
    for (call, nodes) in calls {
        // Twice: the second time the first tool has looked into the rest of the store.
        let (_, whole) = (reading.run(&call), reading.run(&call));
        let handed = handing.run(&call);
        assert_eq!(said(&handed.text), said(&whole.text), "{call}");
        assert_eq!(read.get(), nodes, "{call}");
        assert!(
            handed.text.contains("the host handed over"),
            "{}",
            handed.text
        );
        assert!(
            whole
                .text
                .contains("of the host's 150 statements and rules"),
            "{}",
            whole.text
        );
    }
}
