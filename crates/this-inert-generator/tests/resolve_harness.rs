//! `resolve_claims` through the real loop: `Harness::send`, a scripted model that calls the
//! tool, and what the model then reads. Model and clock are fakes; the tool is the real one.
#![cfg(feature = "harness")]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::{Value, json};
use this_harness::{
    Cancel, Clock, Declaration, Delta, Event, Failure, Finish, Harness, Limits, Message, Outcome,
    Reply, Request, Running, Sleep, Stop, ToolCall, Toolbox, Toolboxes, Transport, validate_args,
};
use this_inert_generator::constraints::ConstraintTool;
use this_inert_generator::resolve::{self, AuditTool, ResolveTool, Rule, Theory};

struct FixedClock(Cell<f64>);

impl Clock for FixedClock {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }
    fn sleep(&self, _ms: u64) -> Option<Sleep> {
        None
    }
}

/// A scripted model that keeps every request it was sent.
struct Model {
    replies: RefCell<VecDeque<Reply>>,
    seen: RefCell<Vec<Request>>,
}

fn says(text: &str) -> Reply {
    Reply {
        usage: None,
        served: None,
        text: text.to_string(),
        calls: vec![],
        finish: Finish::Stop,
    }
}

fn asks(calls: &[(&str, &str, Value)]) -> Reply {
    Reply {
        usage: None,
        served: None,
        text: String::new(),
        calls: calls
            .iter()
            .map(|(id, name, arguments)| ToolCall {
                id: id.to_string(),
                name: name.to_string(),
                arguments: arguments.clone(),
            })
            .collect(),
        finish: Finish::Tools,
    }
}

#[async_trait(?Send)]
impl Transport for Model {
    async fn stream(&self, request: &Request, _: &Cancel, delta: Delta) -> Result<Reply, Failure> {
        self.seen.borrow_mut().push(request.clone());
        let reply = self
            .replies
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| says("Done."));
        delta(&reply.text);
        Ok(reply)
    }
}

/// One objective through the loop: the stop, every request the model was sent, the events.
fn run(toolbox: Rc<dyn Toolbox>, replies: Vec<Reply>) -> (Running, Vec<Request>, Vec<Event>) {
    let model = Rc::new(Model {
        replies: RefCell::new(replies.into()),
        seen: RefCell::new(vec![]),
    });
    let events = Rc::new(RefCell::new(vec![]));
    let sink = events.clone();
    let harness = Harness::new(
        "You reason with the tools you are given.",
        Limits::default(),
        model.clone(),
        toolbox,
        move |event| sink.borrow_mut().push(event),
    )
    .with_clock(Rc::new(FixedClock(Cell::new(0.0))));
    let stop = block_on(harness.send("Can I get in?"));
    let seen = model.seen.borrow().clone();
    let events = events.borrow().clone();
    (stop, seen, events)
}

/// What the model read back for the call `id`.
fn read_back(request: &Request, id: &str) -> String {
    request
        .thread()
        .into_iter()
        .find_map(|message| match message {
            Message::Tool {
                id: of, content, ..
            } if of == id => Some(content),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no result for {id}"))
}

fn door() -> Value {
    json!({
        "known": ["door_locked", "!has_key"],
        "assumed": ["can_enter"],
        "rules": [{"name": "needs key", "if": ["door_locked", "can_enter"], "then": ["has_key"]}],
        "why": ["can_enter"]
    })
}

#[test]
fn the_model_calls_the_tool_and_reads_a_checked_answer() {
    let (stop, seen, events) = run(
        Rc::new(ResolveTool::new()),
        vec![
            asks(&[("r1", resolve::TOOL, door())]),
            says("No: the door is locked and I have no key."),
        ],
    );
    assert_eq!(stop, Running::Ran(Stop::Done));
    // The tool is offered, and declared as one that only reads: nothing it answers is
    // taken for an action, and the loop may run it beside other readers.
    let offered = seen[0].tools();
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].name, "resolve_claims");
    assert_eq!(
        ResolveTool::new().declarations(),
        [Declaration::reads("resolve_claims")]
    );
    // The second turn reads the answer, word for word.
    let read = read_back(&seen[1], "r1");
    assert!(read.starts_with("CONFLICT, proved ("), "{read}");
    assert!(
        read.contains("REPAIR, proved the cheapest (cost 1)"),
        "{read}"
    );
    assert!(read.contains("WHY can_enter: RULED OUT, certain"), "{read}");
    // A call that answers is neither a refusal nor a failure, and changes no state.
    let results: Vec<&Event> = events
        .iter()
        .filter(|e| matches!(e, Event::ToolResult { .. }))
        .collect();
    assert_eq!(results.len(), 1);
    assert!(matches!(
        results[0],
        Event::ToolResult { tool, refused: false, failed: false, .. } if tool == "resolve_claims"
    ));
}

#[test]
fn a_request_the_tool_cannot_read_comes_back_as_something_to_correct() {
    let wrong = json!({"known": ["door_locked"], "rules": [{"if": ["door_locked"]}]});
    let (stop, seen, _) = run(
        Rc::new(ResolveTool::new()),
        vec![
            asks(&[("r1", resolve::TOOL, wrong)]),
            asks(&[("r2", resolve::TOOL, door())]),
            says("No."),
        ],
    );
    assert_eq!(stop, Running::Ran(Stop::Done));
    let read = read_back(&seen[1], "r1");
    assert!(
        read.contains("resolve_claims: rule 1: \"if\" goes with \"then\""),
        "{read}"
    );
    // The model corrects its call and gets its answer.
    assert!(read_back(&seen[2], "r2").starts_with("CONFLICT"));
}

/// What a character of a game knows of its world, stated by the game and not by the model.
fn world() -> Theory {
    let mut t = Theory::new();
    let mut lit = |name: &str| t.claim(name).unwrap();
    let (night, gate_shut, guard_awake, seen) = (
        lit("night"),
        lit("gate_shut"),
        lit("guard_awake"),
        lit("player_seen"),
    );
    let (alarm, sneak) = (lit("alarm"), lit("can_sneak_in"));
    t.known(night).unwrap();
    t.rule(Rule::when([night]).then([gate_shut]).named("gate at night"))
        .unwrap();
    t.rule(
        Rule::when([guard_awake, seen])
            .then([alarm])
            .named("guard raises alarm"),
    )
    .unwrap();
    t.rule(Rule::never([gate_shut, sneak]).named("no way through a shut gate"))
        .unwrap();
    t
}

#[test]
fn two_bound_tools_and_the_solver_share_one_harness() {
    let npc = ResolveTool::over(world())
        .named("npc_reason")
        .with_limits(resolve::Limits::QUICK)
        .with_note("Claims: night, gate_shut, guard_awake, player_seen, alarm, can_sneak_in.");
    let toolbox = Toolboxes::new()
        .with(Rc::new(npc))
        .with(Rc::new(ResolveTool::new()))
        .with(Rc::new(ConstraintTool));
    let believed = json!({"known": ["can_sneak_in"], "assumed": ["guard_awake"],
        "what_if": ["player_seen"], "why": ["alarm", "can_sneak_in"]});
    let (stop, seen, _) = run(
        Rc::new(toolbox),
        vec![
            asks(&[
                ("n1", "npc_reason", believed.clone()),
                ("f1", "resolve_claims", believed),
                (
                    "s1",
                    "solve_constraints",
                    json!({"constraints": [{"any": ["a", "b"]}]}),
                ),
            ]),
            says("The gate is shut."),
        ],
    );
    assert_eq!(stop, Running::Ran(Stop::Done));
    let names: Vec<&str> = seen[0].tools().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["npc_reason", "resolve_claims", "solve_constraints"]);
    let bound = &seen[0].tools()[0];
    assert!(
        bound
            .description
            .contains("already holds what its host knows")
    );
    assert!(bound.description.ends_with("alarm, can_sneak_in."));
    // Over the world, what the model calls known gives way to what the game knows.
    let read = read_back(&seen[1], "n1");
    for line in [
        "CONFLICT, proved (",
        "- known \"night\" [host]",
        "- rule 3 (\"no way through a shut gate\") [host]",
        "- stated as known \"can_sneak_in\", held as an assumption",
        "give up stated as known \"can_sneak_in\"",
        "CERTAIN (follows from what is known and supposed and the rules alone): gate_shut, !can_sneak_in",
        "WHY can_sneak_in: RULED OUT, certain (",
    ] {
        assert!(read.contains(line), "{line}\n{read}");
    }
    // The alarm rests on an assumption: it is not certain. Once the call's own statement is
    // given up, the assumption that the guard is awake still stands, and gives it.
    assert!(
        read.contains("AFTER THE REPAIR (follows once the first repair is made): alarm"),
        "{read}"
    );
    assert!(
        read.contains("WHY alarm: FOLLOWS, once the first repair is made ("),
        "{read}"
    );
    // The free tool knows no world: the same words hold together there.
    let read = read_back(&seen[1], "f1");
    assert!(read.starts_with("CONSISTENT"), "{read}");
    assert!(read_back(&seen[1], "s1").starts_with("SOLUTION"));
}

#[test]
fn a_live_tool_reads_the_world_as_it_is_at_each_call() {
    // The gate opens between two calls: the tool was made once.
    let day = Rc::new(Cell::new(false));
    let now = day.clone();
    let tool = ResolveTool::over_live(move || {
        let mut t = world();
        if now.get() {
            // By day what the night gave is no longer known: another world.
            t = Theory::new();
            let open = t.claim("gate_open").unwrap();
            t.known(open).unwrap();
        }
        t
    })
    .named("npc_reason");
    let ask = |arguments: Value| {
        block_on(tool.call(&ToolCall {
            id: "c".into(),
            name: "npc_reason".into(),
            arguments,
        }))
    };
    let night = ask(json!({"why": ["gate_shut"]}));
    assert!(
        night.text.contains("WHY gate_shut: FOLLOWS, certain ("),
        "{}",
        night.text
    );
    day.set(true);
    let noon = ask(json!({"why": ["gate_shut", "gate_open"]}));
    assert!(
        noon.text
            .contains("WHY gate_shut: OPEN: no statement and no rule mentions it"),
        "{}",
        noon.text
    );
    assert!(
        noon.text.contains("WHY gate_open: FOLLOWS, certain ("),
        "{}",
        noon.text
    );
    // A call leaves the host's theory as it found it: the same question, the same answer.
    assert_eq!(
        ask(json!({"known": ["!gate_open"]})).text,
        ask(json!({"known": ["!gate_open"]})).text
    );
    assert_eq!(noon, ask(json!({"why": ["gate_shut", "gate_open"]})));
    // Asked under another name, it refuses: the harness routes by name.
    let other = block_on(tool.call(&ToolCall {
        id: "c".into(),
        name: "resolve_claims".into(),
        arguments: json!({}),
    }));
    assert!(other.refused.is_some());
    assert!(format!("{tool:?}").contains("bound: true"));
}

#[test]
fn the_arguments_fit_the_schema_the_tool_states() {
    let spec = resolve::spec();
    assert_eq!(validate_args(&spec.parameters, &door()), Ok(()));
    let all = json!({
        "choices": [{"name": "k", "values": ["x", "y"]}],
        "known": ["a"], "assumed": [{"claim": "b", "trust": 2}, "c"],
        "rules": [{"at_most": 2, "of": ["a", "b"], "trust": 3}],
        "what_if": ["k=x"], "why": ["b"], "repairs": 2, "consequences": false
    });
    assert_eq!(validate_args(&spec.parameters, &all), Ok(()));
    assert!(validate_args(&spec.parameters, &json!({"facts": []})).is_err());
    // Every field the reader takes is in the schema, and nothing else.
    let outcome: Outcome = resolve::run(&all);
    assert!(outcome.refused.is_none(), "{}", outcome.text);
    assert_eq!(outcome.structured.unwrap()["status"], "consistent");
    let stated: Vec<&String> = spec.parameters["properties"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    for field in &stated {
        let mut one = serde_json::Map::new();
        one.insert((*field).clone(), json!(null));
        let refusal = resolve::run(&Value::Object(one));
        assert!(
            !refusal.text.contains("unknown field"),
            "{field}: {}",
            refusal.text
        );
    }
    assert_eq!(stated.len(), 8);
}

#[test]
fn the_schema_and_reader_agree_on_choice_sizes_and_guarded_defaults() {
    let single = json!({"choices": [{"name": "city", "values": ["A"]}]});
    let pair = json!({"choices": [{"name": "city", "values": ["A", "B"]}]});
    let too_many = json!({"choices": [{"name": "city", "values":
        (0..257).map(|i| i.to_string()).collect::<Vec<_>>()}]});
    for (tool, bound) in [
        (ResolveTool::new(), false),
        (ResolveTool::over(Theory::new()), true),
        (ResolveTool::over_live(Theory::new), true),
    ] {
        let spec = &tool.specs()[0];
        let props = &spec.parameters["properties"];
        let values = &props["choices"]["items"]["properties"]["values"];
        assert_eq!(values["minItems"], if bound { 2 } else { 1 });
        assert_eq!(values["maxItems"], 256);
        assert_eq!(values["uniqueItems"], true);
        assert_eq!(tool.run(&single).invalid_arguments, bound);
        assert!(!tool.run(&pair).invalid_arguments);
        assert!(tool.run(&too_many).invalid_arguments);

        let trust = &props["rules"]["items"]["properties"]["trust"];
        let default = if bound {
            "1000 when absent"
        } else {
            "firm when absent"
        };
        assert!(trust["description"].as_str().unwrap().contains(default));
        assert_eq!(spec.description.contains("never given up"), !bound);
        let order = props["repairs"]["description"].as_str().unwrap();
        assert_eq!(order.contains("host trust first"), bound);

        let args = json!({"what_if": ["x"], "rules": [{"never": ["x"]}]});
        let v = tool.run(&args).structured.unwrap();
        if bound {
            assert_eq!(v["status"], "conflict");
            assert_eq!(v["repairs"][0]["call_cost"], resolve::MAX_TRUST);
            assert_eq!(v["repairs"][0]["host_cost"], 0);
        } else {
            assert_eq!(v["status"], "contradiction");
        }
    }
}

/// A world where two things do not hold: the game says the gate is open at night, and a
/// character is assumed asleep and on watch.
fn broken_world() -> Theory {
    let mut t = world();
    let mut lit = |name: &str| t.claim(name).unwrap();
    let (open, shut) = (lit("gate_open"), lit("gate_shut"));
    let (asleep, watch) = (lit("guard_asleep"), lit("on_watch"));
    t.known(open).unwrap();
    t.rule(Rule::never([open, shut]).named("open or shut"))
        .unwrap();
    t.assume(asleep, 2).unwrap();
    t.assume(watch, 5).unwrap();
    t.rule(Rule::never([asleep, watch]).named("no one watches asleep"))
        .unwrap();
    t
}

#[test]
fn the_audit_is_a_tool_of_its_own_beside_resolve_claims() {
    let toolbox = Toolboxes::new()
        .with(Rc::new(
            ResolveTool::over(broken_world()).named("npc_reason"),
        ))
        .with(Rc::new(AuditTool::over(broken_world())));
    let (stop, seen, events) = run(
        Rc::new(toolbox),
        vec![
            asks(&[("a1", resolve::AUDIT_TOOL, json!({"show": 1}))]),
            asks(&[(
                "n1",
                "npc_reason",
                json!({"why": ["guard_asleep"], "repairs": 2}),
            )]),
            says("The world says the gate is open at night, and the guard cannot be both."),
        ],
    );
    assert_eq!(stop, Running::Ran(Stop::Done));
    // Both are offered, each under its own name, and the audit only reads.
    let names: Vec<&str> = seen[0].tools().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["npc_reason", "audit_claims"]);
    let audit = AuditTool::over(broken_world());
    assert_eq!(audit.declarations(), [Declaration::reads("audit_claims")]);
    // What the model reads: how much does not hold, the first part in full, the other
    // named by a claim to ask about.
    let read = read_back(&seen[1], "a1");
    assert!(read.starts_with("TORN: 2 of the "), "{read}");
    for line in [
        "PART 1 of 2",
        "CONTRADICTION",
        "- known \"gate_open\"",
        "(\"open or shut\")",
        "NOT SHOWN: 1 more part does not hold together. Asking why of one of these reads its \
         part: \"guard_asleep\".",
    ] {
        assert!(read.contains(line), "{line}\n{read}");
    }
    assert!(!read.contains("PART 2"), "{read}");
    // Asked of the claim it named, the bound tool reads that part and finds the conflict,
    // with the ways out the call asks for.
    let read = read_back(&seen[2], "n1");
    assert!(read.starts_with("CONFLICT, proved ("), "{read}");
    assert!(read.contains("give up assumed \"guard_asleep\""), "{read}");
    assert!(read.contains("(\"no one watches asleep\")"), "{read}");
    // Neither call is a refusal or a failure.
    let results = events.iter().filter(|e| {
        matches!(
            e,
            Event::ToolResult {
                refused: false,
                failed: false,
                ..
            }
        )
    });
    assert_eq!(results.count(), 2);
}

#[test]
fn the_audit_states_its_schema_and_keeps_to_the_name_it_was_given() {
    let tool = AuditTool::over(broken_world());
    let spec = &tool.specs()[0];
    assert_eq!(spec.name, resolve::AUDIT_TOOL);
    assert_eq!(validate_args(&spec.parameters, &json!({})), Ok(()));
    assert_eq!(
        validate_args(&spec.parameters, &json!({"show": 50})),
        Ok(())
    );
    // The harness refuses a field the schema does not state and a count that is not a
    // number; the bounds of the count, which it does not read, the tool refuses itself.
    for (wrong, by_schema) in [
        (json!({"why": ["a"]}), true),
        (json!({"show": "all"}), true),
        (json!({"show": 51}), false),
        (json!({"show": -1}), false),
    ] {
        let schema = validate_args(&spec.parameters, &wrong);
        assert_eq!(schema.is_err(), by_schema, "{wrong}: {schema:?}");
        assert!(tool.run(&wrong).invalid_arguments, "{wrong}");
    }
    let ask = |tool: &AuditTool, name: &str, arguments: Value| {
        block_on(tool.call(&ToolCall {
            id: "c".into(),
            name: name.into(),
            arguments,
        }))
    };
    // The harness routes by name: asked under another, it refuses.
    assert!(ask(&tool, "resolve_claims", json!({})).refused.is_some());
    let found = ask(&tool, resolve::AUDIT_TOOL, json!({}))
        .structured
        .unwrap();
    assert_eq!(found["status"], "torn");
    assert_eq!(found["torn"], 2);
    assert_eq!(found["shown"].as_array().map(Vec::len), Some(2));
    // Eight pigeons in seven holes: the usual limits of a call settle that it cannot be.
    let holes: Vec<String> = (0..7).map(|h| format!("h{h}")).collect();
    let mut hard = Theory::new();
    for pigeon in 0..8 {
        hard.choice(&format!("p{pigeon}"), &holes).unwrap();
    }
    for hole in &holes {
        let there: Vec<_> = (0..8)
            .map(|pigeon| hard.pick(&format!("p{pigeon}"), hole).unwrap())
            .collect();
        hard.rule(Rule::at_most(1, there)).unwrap();
    }
    let settled = ask(
        &AuditTool::over(hard.clone()),
        resolve::AUDIT_TOOL,
        json!({}),
    );
    assert_eq!(settled.structured.unwrap()["status"], "torn");
    // Under the name the host gives it, and within the limits the host gives it, too
    // small to settle that part: it says that it does not know, not that the host holds.
    let quick = AuditTool::over(hard)
        .named("check_world")
        .with_limits(resolve::Limits::QUICK);
    assert_eq!(quick.specs()[0].name, "check_world");
    assert_eq!(quick.declarations(), [Declaration::reads("check_world")]);
    let open = ask(&quick, "check_world", json!({}));
    assert!(open.text.starts_with("UNSETTLED: "), "{}", open.text);
    assert!(
        open.text
            .ends_with("within the limits of that call: \"p0=h0\"."),
        "{}",
        open.text
    );
    let found = open.structured.unwrap();
    assert_eq!(found["status"], "unsettled");
    assert_eq!(
        (&found["torn"], &found["unsettled"]),
        (&json!(0), &json!(1))
    );
    assert_eq!(found["not_settled"], json!(["p0=h0"]));
    assert!(format!("{quick:?}").contains("check_world"));
}
