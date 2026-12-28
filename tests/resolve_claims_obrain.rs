//! `resolve_claims` bound to an obrain store, through the real loop.
//!
//! The tool is the one a host gets: [`this::raisonnement::outil`]. At each call it starts
//! from the nodes the call names, follows the store's edges and reads nothing else: what the
//! model is told follows what the store holds at that moment, and what the store holds is
//! never the model's to overrule.
//!
//! The store is written the way the conceptual layer writes it — `Claim`, `Evidence` and
//! `Event` nodes named by `name`, and the edges `DEPEND_DE`, `REFUTE` and `SOUTIENT`. A
//! `statut` written on a claim is what the answer is compared with, never a premise.
#![cfg(feature = "obrain-raisonnement")]

use async_trait::async_trait;
use obrain_common::types::{NodeId, Value};
use serde_json::json;
use std::{cell::RefCell, collections::VecDeque, rc::Rc, sync::Arc};
use this::raisonnement::{Affirmations, Nomenclature, outil};
use this::storage::ObrainStore;
use this_harness::{
    Cancel, Delta, Event, Failure, Finish, Harness, Limits, Reply, Request, Running, Stop,
    ToolCall, Transport,
};
use this_inert_generator::resolve::{self, Level, Lit, Query, ResolveTool, Status, Theory};

const CLAIM: &str = "Claim";
const EVIDENCE: &str = "Evidence";
const EVENT: &str = "Event";

/// The store's claims as the solver reads them, in the nomenclature a host gets by default.
fn claims(store: &Arc<ObrainStore>) -> Affirmations {
    Affirmations::new(store.clone(), Nomenclature::default())
}

/// The theory of the whole store.
fn theory_of(store: &Arc<ObrainStore>) -> Result<Theory, String> {
    claims(store).theorie()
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
    let harness = Harness::new(
        "You check what you believe against the store.",
        Limits::default(),
        Rc::new(Script(RefCell::new(script.into()))),
        // The tool a host gets, over the store as it is at each call.
        Rc::new(outil(store.clone(), Nomenclature::default())),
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
/// and cuts the theory itself, and by the tool a host gets, which follows the edges from
/// the named nodes. Same answers, on the same handful of statements.
#[test]
fn a_store_hands_over_only_what_a_call_reaches() {
    let temp = tempfile::tempdir().unwrap();
    let store = ObrainStore::open(temp.path().join("claims.obrain")).unwrap();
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
        // A dated fact is known as it stands: here it rules a claim out.
        if pair == 2 {
            let fact = node(&store, EVENT, "event:b2-withdrawn@2026-10-02");
            graph.create_edge(fact, b, "REFUTE");
        }
    }
    store.commit_wal().unwrap();

    let reading = {
        let store = store.clone();
        ResolveTool::over_live(move || theory_of(&store).expect("the store reads"))
    };
    // The tool indexes the names itself: nothing was indexed before it.
    assert!(!store.db().has_property_index("name"));
    let handing = outil(store.clone(), Nomenclature::default());
    assert!(store.db().has_property_index("name"));
    // A rule is called by its rank, which is the whole theory's in one and the part's in
    // the other; the order of repairs is said by the one that knows the whole host; the
    // last line says what was read.
    let said = |text: &str| -> Vec<String> {
        let unranked = |line: &str| {
            let mut out = String::new();
            let mut rest = line;
            while let Some(at) = rest.find("rule ") {
                out.push_str(&rest[..at + 5]);
                rest = rest[at + 5..].trim_start_matches(|c: char| c.is_ascii_digit());
            }
            (out + rest).replace("proved optimal in this order", "proved the cheapest")
        };
        let lines = text
            .lines()
            .filter(|line| !line.starts_with("SCOPE") && !line.starts_with("REPAIR ORDER"));
        lines.map(unranked).collect()
    };
    let read = |outcome: &this_harness::Outcome| {
        outcome.structured.as_ref().expect("an answer")["scope"]["read"].clone()
    };
    let calls = [
        // The chain the observation broke: 4 nodes, 3 edges.
        (json!({"why": [format!("!{LOG}")]}), 4, 7),
        (json!({"known": [UNBUILDABLE], "repairs": 2}), 4, 7),
        // The two claims a support links.
        (json!({"what_if": [DOCSTRING]}), 2, 3),
        // A pair that holds, a pair that does not, and both at once.
        (
            json!({"assumed": [{"claim": "!claim:b1", "trust": 3}]}),
            2,
            3,
        ),
        (json!({"why": ["claim:a4"]}), 3, 5),
        // A pair a dated fact rules out.
        (json!({"why": ["!claim:a2"]}), 3, 5),
        (json!({"known": ["claim:a1", "claim:a4"]}), 5, 8),
        // Nothing of the store.
        (json!({"known": ["claim:new"]}), 0, 0),
    ];
    // A call that names and states nothing asks for the whole store, which this tool
    // never reads: it says so instead of answering on nothing. The tool bound to the whole
    // theory answers it, and finds the store torn.
    for call in [json!({}), json!({"repairs": 2})] {
        let handed = handing.run(&call);
        assert_eq!(handed.failed.as_deref(), Some("whole host unavailable"));
        assert!(handed.structured.is_none(), "{}", handed.text);
        assert!(
            handed.text.contains("only return named parts"),
            "{}",
            handed.text
        );
        let whole = reading.run(&call);
        assert!(
            whole.failed.is_none() && whole.refused.is_none(),
            "{}",
            whole.text
        );
        let status = whole.structured.as_ref().expect("an answer")["status"].clone();
        assert_ne!(status, json!("consistent"), "{}", whole.text);
    }
    for (call, nodes, statements) in calls {
        // Twice: the second time the first tool has looked into the rest of the store.
        let (_, whole) = (reading.run(&call), reading.run(&call));
        let handed = handing.run(&call);
        assert_eq!(said(&handed.text), said(&whole.text), "{call}");
        assert_eq!(
            (read(&handed), read(&whole)),
            (json!(statements), json!(statements))
        );
        assert!(
            handed.text.contains("the host handed over"),
            "{}",
            handed.text
        );
        assert!(
            whole
                .text
                .contains("of the host's 152 statements and rules"),
            "{}",
            whole.text
        );
        // The nodes the store read for it.
        let names = resolve::mentioned(&call);
        assert_eq!(
            claims(&store).theorie_autour(&names).unwrap().1,
            nodes,
            "{call}"
        );
    }
    // The fact is known, not assumed: what depends on the claim it rules out falls for
    // certain.
    let fallen = handing.run(&json!({"why": ["!claim:a2"]}));
    assert!(
        fallen.text.contains("WHY !claim:a2: FOLLOWS, certain"),
        "{}",
        fallen.text
    );
    // Another nomenclature reads another store: here nothing is a claim.
    let other = Nomenclature {
        affirmations: vec!["Belief".into()],
        observations: vec![],
        faits: vec![],
        ..Nomenclature::default()
    };
    let nothing = outil(store.clone(), other).run(&json!({"why": [LOG]}));
    assert_eq!(read(&nothing), json!(0), "{}", nothing.text);
}
