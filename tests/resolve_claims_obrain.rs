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
use this::raisonnement::{Affirmations, Nomenclature, outil, outil_diagnostic};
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
        // Cut where the edges are followed: at what the store states as known, and at what
        // does not hold because of that.
        ResolveTool::over_live(move || theory_of(&store).expect("the store reads"))
            .cut_as_read_by_edges()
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
    // Each call with the statements and rules it is answered on; and, of its names taken as
    // asked about, how many nodes say something there.
    let calls = [
        // The last claim of the chain the observation broke: its own assumption, and what
        // rules it out, which is the observation and three edges. The two claims between are
        // read by their edges; that they are assumed is of no matter here.
        (json!({"why": [format!("!{LOG}")]}), 5, 2),
        // Stated by the call and not asked about: only what rules it out.
        (json!({"known": [UNBUILDABLE], "repairs": 2}), 3, 2),
        // The two claims a support links.
        (json!({"what_if": [DOCSTRING]}), 3, 2),
        // A pair that holds, one of a pair that does not, and both at once.
        (
            json!({"assumed": [{"claim": "!claim:b1", "trust": 3}]}),
            3,
            2,
        ),
        (json!({"why": ["claim:a4"]}), 4, 2),
        // A pair a dated fact rules out.
        (json!({"why": ["!claim:a2"]}), 4, 2),
        (json!({"known": ["claim:a1", "claim:a4"]}), 6, 4),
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
    for (call, statements, nodes) in calls {
        // Twice: the second time the first tool has looked into the rest of the store.
        let (_, whole) = (reading.run(&call), reading.run(&call));
        let handed = handing.run(&call);
        assert_eq!(said(&handed.text), said(&whole.text), "{call}");
        assert_eq!(
            (read(&handed), read(&whole)),
            (json!(statements), json!(statements)),
            "{call}"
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

/// A dated fact that many claims rest on ends the chain of edges: a call about one claim
/// reads that claim and that the fact is known, not the other claims the fact gives a
/// reason for. The tool a host gets and the tool that reads the whole store and cuts the
/// theory itself say the same, on the same statements; of the fact, an answer says how
/// much it read.
#[test]
fn a_fact_many_claims_cite_is_read_once() {
    const RELEASE: &str = "event:release@2026-12-01";
    let temp = tempfile::tempdir().unwrap();
    let store = ObrainStore::open(temp.path().join("claims.obrain")).unwrap();
    let release = node(&store, EVENT, RELEASE);
    let budget = node(&store, EVENT, "event:budget-voted@2026-11-20");
    for i in 0..30 {
        let graph = store.db().graph_store_mut();
        let plan = node(&store, CLAIM, &format!("claim:plan{i}"));
        let step = node(&store, CLAIM, &format!("claim:step{i}"));
        graph.create_edge(release, plan, "SOUTIENT");
        graph.create_edge(step, plan, "DEPEND_DE");
        graph.create_edge(step, budget, "DEPEND_DE");
        if i == 4 {
            let seen = node(&store, EVIDENCE, "evidence:plan4-dropped");
            store
                .db()
                .set_node_property(seen, "reproductible", Value::from(true));
            graph.create_edge(seen, plan, "REFUTE");
        }
    }
    store.commit_wal().unwrap();
    let reading = {
        let store = store.clone();
        // Cut where the edges are followed: at what the store states as known, and at what
        // does not hold because of that.
        ResolveTool::over_live(move || theory_of(&store).expect("the store reads"))
            .cut_as_read_by_edges()
    };
    let handing = outil(store.clone(), Nomenclature::default());
    let scope = |outcome: &this_harness::Outcome| {
        outcome.structured.as_ref().expect("an answer")["scope"].clone()
    };
    let answers = |outcome: &this_harness::Outcome| {
        let mut answer = outcome.structured.clone().expect("an answer");
        let fields = answer.as_object_mut().expect("fields");
        fields.remove("scope");
        // The work of the search, and the places of statements in two theories.
        fields.remove("conflicts");
        let text = serde_json::to_string(&answer).unwrap();
        let mut out = String::new();
        let mut rest = text.as_str();
        for key in ["\"id\":", "\"rule\":", "rule "] {
            let mut kept = String::new();
            while let Some(at) = rest.find(key) {
                kept.push_str(&rest[..at + key.len()]);
                rest = rest[at + key.len()..].trim_start_matches(|c: char| c.is_ascii_digit());
            }
            kept.push_str(rest);
            out = kept;
            rest = out.as_str();
        }
        out.replace("proved optimal in this order", "proved the cheapest")
    };
    let all = theory_of(&store).unwrap().size();
    assert_eq!(all, 154);

    // One plan and its step: 2 claims, the two facts, 3 rules. Four nodes of 63.
    let call = json!({"why": ["claim:step6"], "assumed": [{"claim": "!claim:plan6", "trust": 9}]});
    let (_, whole) = (reading.run(&call), reading.run(&call));
    let handed = handing.run(&call);
    assert_eq!(answers(&handed), answers(&whole), "{}", handed.text);
    assert_eq!(scope(&handed)["read"], json!(7), "{}", handed.text);
    assert_eq!(scope(&whole)["read"], json!(7), "{}", whole.text);
    assert_eq!(scope(&whole)["of"], json!(all));
    // The vote is what the other steps could give, resting on it; the release gives a
    // reason for every plan and nothing in the store would give it.
    for outcome in [&handed, &whole] {
        assert_eq!(
            scope(outcome)["known_named_elsewhere"],
            json!(1),
            "{}",
            outcome.text
        );
        assert!(
            outcome
                .text
                .contains("1 claim read here as known may also be given by something of the host"),
            "{}",
            outcome.text
        );
    }
    let names = resolve::mentioned(&call);
    assert_eq!(claims(&store).theorie_autour(&names).unwrap().1, 4);

    // The plan an observation refutes. No edge reaches the observation, which the store
    // says without reading any: nothing else would give it, and it is said needed.
    let call = json!({"why": ["!claim:step4"]});
    let (_, whole) = (reading.run(&call), reading.run(&call));
    let handed = handing.run(&call);
    assert_eq!(answers(&handed), answers(&whole), "{}", handed.text);
    // Its own assumption, the observation and the two edges that rule it out, and what could
    // have done so as well: that it needs the vote, which is known.
    assert_eq!(scope(&handed)["read"], json!(6), "{}", handed.text);
    assert!(handed.text.starts_with("CONFLICT"), "{}", handed.text);
    let grounds = handed.structured.as_ref().expect("an answer")["why"][0]["from"].clone();
    let seen = grounds
        .as_array()
        .expect("grounds")
        .iter()
        .find(|g| g["literal"] == "evidence:plan4-dropped")
        .expect("the observation among the grounds");
    assert_eq!(seen["needed"], json!(true), "{}", handed.text);

    // Asked why of the fact, a call reads all that names it: the whole store, but for the
    // three things said of the step whose plan was dropped, which falls with it.
    let call = json!({"why": [RELEASE]});
    let (_, whole) = (reading.run(&call), reading.run(&call));
    let handed = handing.run(&call);
    assert_eq!(answers(&handed), answers(&whole), "{}", handed.text);
    assert_eq!(scope(&handed)["read"], json!(all - 3), "{}", handed.text);
    assert_eq!(scope(&whole)["read"], json!(all - 3), "{}", whole.text);
    // Cited in a rule of the call, the fact is read as known, alone.
    let call =
        json!({"rules": [{"if": [RELEASE], "then": ["claim:shipped"]}], "why": ["claim:shipped"]});
    let (_, whole) = (reading.run(&call), reading.run(&call));
    let handed = handing.run(&call);
    assert_eq!(answers(&handed), answers(&whole), "{}", handed.text);
    assert_eq!(scope(&handed)["read"], json!(1), "{}", handed.text);
    assert_eq!(scope(&whole)["read"], json!(1), "{}", whole.text);
}

/// Two observations the store holds for certain and that rule each other out: no call that
/// asks about a claim resting on one of them sees it, since what is held as known is read
/// as known. The audit reads the whole store and shows it, beside the conflict a call
/// would have found, and says so again as the store is at each call.
#[test]
fn an_audit_shows_what_no_call_was_about() {
    const UP: &str = "evidence:service-up@2026-12-20";
    const DOWN: &str = "evidence:service-down@2026-12-20";
    const DEPLOYED: &str = "claim:the-fix-is-deployed";
    let temp = tempfile::tempdir().unwrap();
    let store = ObrainStore::open(temp.path().join("claims.obrain")).unwrap();
    let lost = seeded(&store);
    let audit = outil_diagnostic(store.clone(), Nomenclature::default());
    let found = |outcome: &this_harness::Outcome| outcome.structured.clone().expect("an answer");

    // Nothing observed: five claims in two parts, and all of it holds.
    let sound = audit.run(&json!({}));
    assert!(sound.text.starts_with("HOLDS: "), "{}", sound.text);
    assert_eq!(found(&sound)["status"], "holds");
    assert_eq!(found(&sound)["parts"], 2, "{}", sound.text);

    // An observation refutes the first claim of the chain, and two observations the store
    // holds for certain rule each other out; a claim rests on one of them.
    observe(&store, lost);
    {
        let db = store.db();
        let (up, down) = (node(&store, EVIDENCE, UP), node(&store, EVIDENCE, DOWN));
        for seen in [up, down] {
            db.set_node_property(seen, "reproductible", Value::from(true));
        }
        let deployed = node(&store, CLAIM, DEPLOYED);
        let graph = db.graph_store_mut();
        graph.create_edge(down, up, "REFUTE");
        graph.create_edge(deployed, up, "DEPEND_DE");
        store.commit_wal().unwrap();
    }
    // A call about the claim reads its part, and what it rests on as known: nothing there
    // is in conflict, and nothing is said of the other observation.
    let asked = outil(store.clone(), Nomenclature::default()).run(&json!({"why": [DEPLOYED]}));
    assert!(asked.text.starts_with("CONSISTENT"), "{}", asked.text);
    assert!(!asked.text.contains(DOWN), "{}", asked.text);

    // The same tool, the store as it is now: four parts do not hold, the two observations
    // and each claim of the chain, which what was observed rules out one by one.
    let torn = audit.run(&json!({}));
    let read = found(&torn);
    assert_eq!(read["status"], "torn", "{}", torn.text);
    assert_eq!((&read["torn"], &read["unsettled"]), (&json!(4), &json!(0)));
    assert_eq!(read["statements"], json!(theory_of(&store).unwrap().size()));
    let shown = read["shown"].as_array().expect("parts shown");
    let part = |status: &str| {
        shown
            .iter()
            .find(|part| part["answer"]["status"] == status)
            .unwrap_or_else(|| panic!("no part in {status}\n{}", torn.text))
    };
    // What is certain and cannot hold: the two observations and the edge between them.
    let certain = part("contradiction");
    let mut names: Vec<&str> = certain["names"]
        .as_array()
        .expect("names")
        .iter()
        .map(|name| name.as_str().expect("a name"))
        .collect();
    names.sort_unstable();
    assert_eq!(names, [DOWN, UP], "{}", torn.text);
    assert_eq!(certain["statements"], 3, "{}", torn.text);
    // The chain an observation refutes: its three claims are what to give up, each on its
    // own and shown with what rules it out, one edge more for each.
    let chain: Vec<_> = { shown.iter() }
        .filter(|part| part["answer"]["status"] == "conflict")
        .collect();
    let statements = |part: &serde_json::Value| part["statements"].as_u64().expect("a count");
    let mut sizes: Vec<u64> = chain.iter().map(|part| statements(part)).collect();
    sizes.sort_unstable();
    assert_eq!(sizes, [3, 4, 5], "{}", torn.text);
    for part in chain {
        assert_eq!(part["named"], 1, "{}", torn.text);
        let given_up = part["answer"]["repairs"][0]["give_up"].as_array();
        assert_eq!(given_up.map(Vec::len), Some(1), "{}", torn.text);
    }
    for line in [
        "TORN: 4 of the ",
        "PART 1 of 4",
        "PART 4 of 4",
        "CONTRADICTION",
        "CONFLICT",
    ] {
        assert!(torn.text.contains(line), "{line}\n{}", torn.text);
    }

    // Asked why of what the audit names for the part, a call reads it and finds the same.
    let literal = certain["ask"].as_str().expect("a literal to ask about");
    let again = outil(store.clone(), Nomenclature::default()).run(&json!({"why": [literal]}));
    assert!(again.text.starts_with("CONTRADICTION"), "{}", again.text);
}

/// What a call costs on a large store, through the tool a host gets, next to the tool that
/// reads the whole store at each call: the figures of `docs/harnais-raisonnement-verifie.md`.
///
/// `PROTOC=… cargo test --release -p this-rs --features obrain-raisonnement --test
/// resolve_claims_obrain store_scale -- --ignored --nocapture`.
#[test]
#[ignore = "measures time; run by hand"]
fn store_scale() {
    use std::time::Instant;
    let ms = |from: Instant| from.elapsed().as_secs_f64() * 1e3;
    for (claims, chain) in [(10_000usize, 10usize), (100_000, 10), (100_000, 1_000)] {
        let temp = tempfile::tempdir().unwrap();
        let store = ObrainStore::open(temp.path().join("claims.obrain")).unwrap();
        // Chains of dependencies; one chain in fifty refuted at its root by an observation.
        let start = Instant::now();
        let mut before = None;
        for i in 0..claims {
            let claim = node(&store, CLAIM, &format!("claim:c{i}"));
            let graph = store.db().graph_store_mut();
            if i % chain != 0 {
                graph.create_edge(claim, before.unwrap(), "DEPEND_DE");
            } else if (i / chain) % 50 == 1 {
                let seen = node(&store, EVIDENCE, &format!("evidence:not-c{i}"));
                store
                    .db()
                    .set_node_property(seen, "reproductible", Value::from(true));
                graph.create_edge(seen, claim, "REFUTE");
            }
            before = Some(claim);
        }
        store.commit_wal().unwrap();
        let written = ms(start);

        let start = Instant::now();
        let handing = outil(store.clone(), Nomenclature::default());
        let indexed = ms(start);
        let timed = |tool: &ResolveTool, call: &serde_json::Value| -> (f64, f64) {
            let start = Instant::now();
            let first = tool.run(call);
            assert!(
                first.failed.is_none() && first.refused.is_none(),
                "{}",
                first.text
            );
            let first = ms(start);
            let mut after: Vec<f64> = (0..7)
                .map(|_| {
                    let start = Instant::now();
                    let _ = tool.run(call);
                    ms(start)
                })
                .collect();
            after.sort_by(|a, b| a.total_cmp(b));
            (first, after[3])
        };
        // A chain that holds, then the refuted one.
        let sound = json!({"why": ["claim:c5"], "assumed": [{"claim": "!claim:c8", "trust": 3}]});
        let torn = json!({"why": [format!("!claim:c{}", chain + chain / 2)], "repairs": 2});
        let (sound_first, sound_after) = timed(&handing, &sound);
        let (_, torn_after) = timed(&handing, &torn);
        // Of which reading the store: the nodes and edges the call reaches, made a theory.
        let reading = |call: &serde_json::Value| -> f64 {
            let (names, asked) = (resolve::mentioned(call), resolve::asked(call));
            let graph = Affirmations::new(store.clone(), Nomenclature::default());
            let mut times: Vec<f64> = (0..15)
                .map(|_| {
                    let start = Instant::now();
                    let _ = resolve::graph::theory_for(&graph, &names, &asked).expect("it reads");
                    ms(start)
                })
                .collect();
            times.sort_by(|a, b| a.total_cmp(b));
            times[7]
        };
        let (sound_read, torn_read) = (reading(&sound), reading(&torn));
        let start = Instant::now();
        let theory = theory_of(&store).expect("the store reads");
        let read_whole = ms(start);
        let statements = theory.size();
        println!(
            "{claims} claims in chains of {chain} ({statements} statements and rules), written \
             in {written:.0} ms, names indexed in {indexed:.1} ms: a call on a chain that holds \
             {sound_after:.3} ms (first {sound_first:.3} ms; reading the store \
             {sound_read:.4} ms of it), on a refuted chain {torn_after:.3} ms (reading \
             {torn_read:.4} ms); reading the whole store into a theory {read_whole:.0} ms"
        );
        // The audit: the whole store read, then each part judged, the first five that do
        // not hold shown in full.
        let audit = outil_diagnostic(store.clone(), Nomenclature::default());
        let mut found = json!(null);
        let mut times: Vec<f64> = (0..3)
            .map(|_| {
                let start = Instant::now();
                let outcome = audit.run(&json!({}));
                let took = ms(start);
                found = outcome.structured.expect("an answer");
                took
            })
            .collect();
        times.sort_by(|a, b| a.total_cmp(b));
        println!(
            "    an audit of it {:.0} ms: {} of its {} parts do not hold, {} shown",
            times[1],
            found["torn"],
            found["parts"],
            found["shown"].as_array().map_or(0, Vec::len)
        );
    }
}

/// What a call costs on a store whose chains all cite a few facts held as known: the
/// figures of `docs/harnais-raisonnement-verifie.md`. Every chain of ten claims rests on
/// one of `hubs` dated facts, so a chain of edges links every claim of the store to every
/// other through those facts.
///
/// `PROTOC=… cargo test --release -p this-rs --features obrain-raisonnement --test
/// resolve_claims_obrain hub_scale -- --ignored --nocapture`.
#[test]
#[ignore = "measures time; run by hand"]
fn hub_scale() {
    use std::time::Instant;
    let ms = |from: Instant| from.elapsed().as_secs_f64() * 1e3;
    for (claims, hubs) in [
        (10_000usize, 10usize),
        (100_000, 10),
        (100_000, 1_000),
        (100_000, 1),
    ] {
        let chain = 10;
        let temp = tempfile::tempdir().unwrap();
        let store = ObrainStore::open(temp.path().join("claims.obrain")).unwrap();
        let facts: Vec<NodeId> = (0..hubs)
            .map(|h| node(&store, EVENT, &format!("event:e{h}")))
            .collect();
        let mut before = None;
        for i in 0..claims {
            let claim = node(&store, CLAIM, &format!("claim:c{i}"));
            let graph = store.db().graph_store_mut();
            if i % chain != 0 {
                graph.create_edge(claim, before.unwrap(), "DEPEND_DE");
            } else {
                // The root of each chain is what a dated fact gives a reason for.
                graph.create_edge(facts[(i / chain) % hubs], claim, "SOUTIENT");
                if (i / chain) % 50 == 1 {
                    let seen = node(&store, EVIDENCE, &format!("evidence:not-c{i}"));
                    store
                        .db()
                        .set_node_property(seen, "reproductible", Value::from(true));
                    graph.create_edge(seen, claim, "REFUTE");
                }
            }
            before = Some(claim);
        }
        store.commit_wal().unwrap();
        let handing = outil(store.clone(), Nomenclature::default());
        let timed = |call: &serde_json::Value| -> (f64, u64) {
            let first = handing.run(call);
            assert!(
                first.failed.is_none() && first.refused.is_none(),
                "{}",
                first.text
            );
            let read = first.structured.as_ref().unwrap()["scope"]["read"]
                .as_u64()
                .unwrap();
            let mut after: Vec<f64> = (0..5)
                .map(|_| {
                    let start = Instant::now();
                    let _ = handing.run(call);
                    ms(start)
                })
                .collect();
            after.sort_by(|a, b| a.total_cmp(b));
            (after[2], read)
        };
        let sound = json!({"why": ["claim:c5"], "assumed": [{"claim": "!claim:c8", "trust": 3}]});
        let torn = json!({"why": [format!("!claim:c{}", chain + chain / 2)], "repairs": 2});
        let cited = json!({
            "why": ["claim:c5"],
            "rules": [{"if": ["event:e0"], "then": ["claim:c7"]}],
        });
        let (sound_ms, sound_read) = timed(&sound);
        let (torn_ms, torn_read) = timed(&torn);
        let (cited_ms, cited_read) = timed(&cited);
        // Why of a fact itself: everything that names it, which is all the fact supports.
        let (fact_ms, fact_read) = timed(&json!({"why": ["event:e0"]}));
        // Of which reading the store: the nodes and edges the call reaches, made a theory.
        let reading = |call: &serde_json::Value| -> f64 {
            let (names, asked) = (resolve::mentioned(call), resolve::asked(call));
            let graph = Affirmations::new(store.clone(), Nomenclature::default());
            let mut times: Vec<f64> = (0..51)
                .map(|_| {
                    let start = Instant::now();
                    let _ = resolve::graph::theory_for(&graph, &names, &asked).expect("it reads");
                    ms(start)
                })
                .collect();
            times.sort_by(|a, b| a.total_cmp(b));
            times[25]
        };
        let (sound_reading, torn_reading, cited_reading) =
            (reading(&sound), reading(&torn), reading(&cited));
        println!(
            "{claims} claims in chains of {chain} resting on {hubs} facts: a call on a chain \
             that holds {sound_ms:.3} ms ({sound_read} statements and rules read, reading the \
             store {sound_reading:.4} ms of it), on a refuted chain {torn_ms:.3} ms \
             ({torn_read} read, reading {torn_reading:.4} ms), one that cites a fact in a rule \
             of its own {cited_ms:.3} ms ({cited_read} read, reading {cited_reading:.4} ms), \
             one that asks why of a fact {fact_ms:.1} ms ({fact_read} read)"
        );
    }
}

/// What a call costs on a store where `n` claims rest on one that an observation refutes:
/// the figures of `docs/harnais-raisonnement-verifie.md`. Why one of them is out, and why
/// the claim refuted is.
///
/// `PROTOC=… cargo test --release -p this-rs --features obrain-raisonnement --test
/// resolve_claims_obrain refuted_store_scale -- --ignored --nocapture`.
#[test]
#[ignore = "measures time; run by hand"]
fn refuted_store_scale() {
    use std::time::Instant;
    let ms = |from: Instant| from.elapsed().as_secs_f64() * 1e3;
    for claims in [1_000usize, 10_000, 100_000] {
        let temp = tempfile::tempdir().unwrap();
        let store = ObrainStore::open(temp.path().join("claims.obrain")).unwrap();
        let base = node(&store, CLAIM, "claim:base");
        // Refuted first or last: where the edge stands among those that reach the claim.
        let seen = node(&store, EVIDENCE, "evidence:not-base");
        store
            .db()
            .set_node_property(seen, "reproductible", Value::from(true));
        let graph = store.db().graph_store_mut();
        graph.create_edge(seen, base, "REFUTE");
        for i in 0..claims {
            let claim = node(&store, CLAIM, &format!("claim:c{i}"));
            graph.create_edge(claim, base, "DEPEND_DE");
        }
        store.commit_wal().unwrap();
        let handing = outil(store.clone(), Nomenclature::default());
        let timed = |call: &serde_json::Value| -> (f64, u64) {
            let first = handing.run(call);
            assert!(
                first.failed.is_none() && first.refused.is_none(),
                "{}",
                first.text
            );
            let read = first.structured.as_ref().unwrap()["scope"]["read"]
                .as_u64()
                .unwrap();
            let mut times: Vec<f64> = (0..5)
                .map(|_| {
                    let start = Instant::now();
                    let _ = handing.run(call);
                    ms(start)
                })
                .collect();
            times.sort_by(|a, b| a.total_cmp(b));
            (times[2], read)
        };
        let (one, one_read) = timed(&json!({"why": ["!claim:c7"]}));
        let (hub, hub_read) = timed(&json!({"why": ["!claim:base"]}));
        println!(
            "{claims} claims resting on a refuted one: why one of them is out {one:.3} ms \
             ({one_read} statements and rules read), why the refuted one is {hub:.3} ms \
             ({hub_read} read)"
        );
    }
}

/// The rhizome of Elun, written as it is written: `cle` names, French labels,
/// `confiance` in three levels, `reproductible: "oui"` with its `preuve`, closed
/// validity, and `REMPLACE`. Read through the store path with
/// `Nomenclature::rhizome()`, no hand-written `Graph`.
#[test]
fn the_rhizome_reads_as_it_is_written() {
    let temp = tempfile::tempdir().unwrap();
    let store = ObrainStore::open(temp.path().join("rhizome.obrain")).unwrap();
    let db = store.db();
    let fait = |cle: &str, confiance: &str, valide: &str, repro: &str, preuve: &str| {
        let id = db.create_node(&["Fait"]);
        db.set_node_property(id, "cle", Value::from(cle));
        db.set_node_property(id, "confiance", Value::from(confiance));
        db.set_node_property(id, "valide", Value::from(valide));
        db.set_node_property(id, "reproductible", Value::from(repro));
        db.set_node_property(id, "preuve", Value::from(preuve));
        id
    };
    // The lifted ceiling: reproducible, with its proof, held as known.
    let leve = fait(
        "fait:plafond-64-leve",
        "certain",
        "oui",
        "oui",
        "commit d5e65bd",
    );
    // The two closed facts of the history.
    let plafond = fait(
        "fait:obrain-plafond-64-etiquettes",
        "observe",
        "non",
        "non",
        "",
    );
    let types = fait("fait:types-fins-propriete", "observe", "non", "non", "");
    // Reproducible claimed without proof: not known, only assumed.
    let sans_preuve = fait("fait:sans-preuve", "infere", "oui", "oui", "");
    let graph = db.graph_store_mut();
    graph.create_edge(leve, plafond, "REMPLACE");
    graph.create_edge(types, plafond, "DEPEND_DE");
    graph.create_edge(sans_preuve, leve, "REFUTE");
    // An associative edge carries no rule and is not read.
    graph.create_edge(leve, sans_preuve, "CONCERNE");
    store.commit_wal().unwrap();

    // Current reading: closed facts are history, not claims;
    // the unproven "reproducible" fact is the one that gives way.
    let claims = Affirmations::new(store.clone(), Nomenclature::rhizome());
    let mut theory = claims.theorie().unwrap();
    let ask = Query {
        why: vec![],
        repairs: 2,
        consequences: true,
    };
    let answer = theory.resolve(&ask, resolve::Limits::DEFAULT);
    assert_eq!(answer.status(), Status::Conflict);
    let not = lit(&mut theory, "!fait:sans-preuve");
    assert_eq!(answer.follows(not), Some(Level::Certain));

    // Historical reading: the closed facts are claims again. What the lifted ceiling, held as
    // known, replaces does not hold, nor what rests on it, nor the unproven fact that refutes
    // it: three parts, each given up on its own, cut in memory as a call by edges cuts them.
    let mut historique = Nomenclature::rhizome();
    historique.inclure_fermes = true;
    let claims = Affirmations::new(store.clone(), historique.clone());
    let theory = claims.theorie().unwrap();
    let audit = theory.audit(resolve::Limits::DEFAULT, 5);
    assert_eq!(audit.torn(), 3, "{}", audit.text());
    let by_edges = theory.audit_as_read_by_edges(resolve::Limits::DEFAULT, 5);
    assert_eq!(by_edges.torn(), 3, "{}", by_edges.text());
    let answer = theory.resolve(&ask, resolve::Limits::DEFAULT);
    assert!(
        answer.cheapest_proved() && answer.no_other_repair(),
        "{answer:?}"
    );
    let repair = &answer.repairs()[0];
    assert_eq!(repair.cost, 55);
    let mut given: Vec<String> = repair.give_up.iter().map(|i| theory.describe(*i)).collect();
    given.sort();
    assert_eq!(
        given,
        [
            "assumed \"fait:obrain-plafond-64-etiquettes\" (trust 25)",
            "assumed \"fait:sans-preuve\" (trust 5)",
            "assumed \"fait:types-fins-propriete\" (trust 25)",
        ]
    );

    // Forty facts rest on the old ceiling. A call about one that rests on it reads what
    // the lifted ceiling replaces, and none of the forty: the store finds the replacing edge
    // among those that reach the old ceiling without reading them.
    for i in 0..40 {
        let dependant = fait(&format!("fait:dependant-{i}"), "infere", "oui", "non", "");
        graph.create_edge(dependant, plafond, "DEPEND_DE");
    }
    store.commit_wal().unwrap();
    let handing = outil(store.clone(), historique);
    let call = json!({"why": ["!fait:types-fins-propriete"]});
    let answer = handing.run(&call);
    let found = answer.structured.as_ref().expect("an answer");
    assert!(
        answer
            .text
            .contains("WHY !fait:types-fins-propriete: FOLLOWS, certain"),
        "{}",
        answer.text
    );
    // Its own assumption, the lifted ceiling, what it replaces and the edge to it.
    assert_eq!(found["scope"]["read"], json!(4), "{}", answer.text);
    assert!(!answer.text.contains("dependant"), "{}", answer.text);
}
