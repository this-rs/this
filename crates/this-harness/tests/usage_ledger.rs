//! S1 — le registre d'usage (`UsageLedger`) : ce qu'il compte, ce qu'il n'atteste pas,
//! ce qu'il ne persiste jamais, et ce qu'il ne change pas quand il est absent.
//!
//! Chaque fait vient du `Recorder` (run final, verdict du run) : un `Ok` dit par l'outil
//! n'est pas une réussite attestée, et un `Stop::Done` non plus.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::{Value, json};

use this_agent::evidence::Declaration;
use this_agent::{Goal, Run, Step, Stop};
use this_harness::exec::{Budget, ExecToolbox};
use this_harness::{
    Cancel, Delta, Event, Failure, Finish, Harness, LedgerRecorder, Limits, MemLedger, Outcome,
    Recorder, Reply, Request, StepFact, ToolCall, ToolSpec, Toolbox, TraceBuilder, Transport,
    UsageLedger, run_facts,
};

// ── doublures ──────────────────────────────────────────────────────────────────

/// Un moteur qui joue des tours écrits d'avance, puis conclut. Il garde chaque requête.
struct Script {
    tours: RefCell<VecDeque<Vec<ToolCall>>>,
    requests: Rc<RefCell<Vec<Request>>>,
}

fn script(tours: Vec<Vec<ToolCall>>) -> (Rc<Script>, Rc<RefCell<Vec<Request>>>) {
    let requests = Rc::new(RefCell::new(Vec::new()));
    (
        Rc::new(Script {
            tours: RefCell::new(tours.into()),
            requests: requests.clone(),
        }),
        requests,
    )
}

#[async_trait(?Send)]
impl Transport for Script {
    async fn stream(&self, request: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        self.requests.borrow_mut().push(request.clone());
        Ok(match self.tours.borrow_mut().pop_front() {
            Some(calls) => Reply {
                usage: None,
                served: None,
                text: String::new(),
                calls,
                finish: Finish::Tools,
            },
            None => Reply {
                usage: None,
                served: None,
                text: "fini".into(),
                calls: vec![],
                finish: Finish::Stop,
            },
        })
    }
}

fn call(id: &str, name: &str, arguments: Value) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: name.into(),
        arguments,
    }
}

fn spec(name: &str, description: &str) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: description.into(),
        parameters: json!({"type":"object","properties":{"q":{"type":"string"}},"required":[]}),
    }
}

/// `lire` lit, `ecrire` écrit et l'état bouge, `ecrire_rien` écrit sans effet,
/// `casse` échoue, `valider` refuse ses paramètres.
struct Host;

#[async_trait(?Send)]
impl Toolbox for Host {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![
            spec("lire", "lit un fichier de notes"),
            spec("lire_vite", "lit un fichier de notes en cache"),
            spec("ecrire", "écrit une note"),
            spec("ecrire_rien", "écrit une note déjà présente"),
            spec("casse", "outil cassé"),
            spec("valider", "valide des paramètres"),
        ]
    }
    fn declarations(&self) -> Vec<Declaration> {
        vec![
            Declaration::reads("lire"),
            Declaration::reads("lire_vite"),
            Declaration::writes("ecrire"),
            Declaration::writes("ecrire_rien"),
            Declaration::reads("casse"),
            Declaration::reads("valider"),
        ]
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        match call.name.as_str() {
            "lire" | "lire_vite" => Outcome::ok("contenu"),
            "ecrire" => Outcome::ok("écrit").observed("v1", "v2"),
            "ecrire_rien" => Outcome::ok("déjà là").observed("v1", "v1"),
            "casse" => Outcome::failed("panne", "panne"),
            "valider" => Outcome::invalid_arguments("q manquant", "q manquant"),
            other => Outcome::refused(format!("inconnu {other}"), "inconnu"),
        }
    }
}

fn run_with(
    toolbox: Rc<dyn Toolbox>,
    tours: Vec<Vec<ToolCall>>,
    recorder: Option<Rc<dyn Recorder>>,
) -> Vec<Request> {
    let (engine, requests) = script(tours);
    let harness = Harness::new(
        "consigne fixe",
        Limits {
            max_tours: 6,
            ..Limits::default()
        },
        engine,
        toolbox,
        |_| {},
    );
    let harness = match recorder {
        Some(recorder) => harness.with_recorder(recorder),
        None => harness,
    };
    let _ = block_on(harness.send("fais-le"));
    requests.take()
}

fn ledger_run(session: &str, ledger: &Rc<MemLedger>, tours: Vec<Vec<ToolCall>>) {
    let recorder: Rc<dyn Recorder> = Rc::new(LedgerRecorder::new(ledger.clone(), session));
    run_with(Rc::new(Host), tours, Some(recorder));
}

fn exec(ledger: Option<Rc<MemLedger>>) -> Rc<ExecToolbox> {
    let tb = ExecToolbox::new(Rc::new(Host), vec![], Budget::default()).unwrap();
    Rc::new(match ledger {
        Some(ledger) => tb.with_usage(ledger),
        None => tb,
    })
}

fn stats(ledger: &MemLedger, tool: &str) -> Option<this_harness::LedgerStats> {
    block_on(ledger.stats(&[tool.to_string()])).remove(tool)
}

// ── ce qui est attesté, ce qui ne l'est pas ───────────────────────────────────

#[test]
fn an_ok_that_proves_nothing_is_counted_but_not_attested() {
    let ledger = Rc::new(MemLedger::new());
    // Stop::Done, une lecture Ok : le verdict est « pas d'avis », rien n'est attesté.
    ledger_run("s", &ledger, vec![vec![call("1", "lire", json!({}))]]);
    let lire = stats(&ledger, "lire").expect("lire est compté");
    assert_eq!(lire.stats.uses, 1);
    assert_eq!(lire.stats.ok, 1);
    assert_eq!(lire.attested_ok, 0, "un Ok non prouvé n'est pas attesté");
}

#[test]
fn done_with_a_write_that_changed_nothing_is_not_attested() {
    let ledger = Rc::new(MemLedger::new());
    ledger_run(
        "s",
        &ledger,
        vec![vec![call("1", "ecrire_rien", json!({}))]],
    );
    let tool = stats(&ledger, "ecrire_rien").unwrap();
    assert_eq!(tool.stats.uses, 1);
    assert_eq!(tool.attested_ok, 0, "Stop::Done seul n'atteste rien");
}

#[test]
fn a_proven_run_attests_its_ok_steps_only() {
    let ledger = Rc::new(MemLedger::new());
    ledger_run(
        "s",
        &ledger,
        vec![vec![
            call("1", "lire", json!({})),
            call("2", "ecrire", json!({})),
        ]],
    );
    assert_eq!(stats(&ledger, "ecrire").unwrap().attested_ok, 1);
    assert_eq!(stats(&ledger, "lire").unwrap().attested_ok, 1);
}

#[test]
fn a_refusal_or_a_failure_is_never_attested_and_refusals_are_not_uses() {
    let ledger = Rc::new(MemLedger::new());
    ledger_run(
        "s",
        &ledger,
        vec![vec![
            call("1", "valider", json!({})),
            call("2", "casse", json!({})),
            call("3", "ecrire", json!({})),
        ]],
    );
    let valider = stats(&ledger, "valider").unwrap();
    assert_eq!(valider.stats.uses, 0, "invalid_arguments ne compte pas");
    assert_eq!(valider.stats.refused, 1);
    assert_eq!(valider.attested_ok, 0);
    let casse = stats(&ledger, "casse").unwrap();
    assert_eq!(casse.stats.uses, 1);
    assert_eq!(casse.stats.failed, 1);
    assert_eq!(casse.attested_ok, 0);
}

#[test]
fn an_unknown_effect_is_neither_a_use_nor_attested() {
    // Un travail lancé (deferred) ou abandonné : la boucle marque l'effet inconnu.
    let mut run = Run::new(Goal::new("g"), 4);
    run.declare(vec![Declaration::writes("ecrire")]);
    let mut step = Step::tool("ecrire", 1).state("a", "b");
    step.index = 0;
    run.record(step);
    run.effet_inconnu(0);
    run.finish(Stop::Done);
    assert_eq!(
        run_facts(&run),
        vec![("ecrire".to_string(), StepFact::Unknown)]
    );

    let ledger = MemLedger::new();
    assert!(block_on(ledger.record_run("s:run-1", &run_facts(&run))));
    let ecrire = stats(&ledger, "ecrire").unwrap();
    assert_eq!(
        (ecrire.stats.uses, ecrire.attested_ok, ecrire.unknown),
        (0, 0, 1)
    );
}

// ── chaque appel compté une fois ──────────────────────────────────────────────

#[test]
fn direct_and_internal_execute_calls_are_each_counted_once() {
    let ledger = Rc::new(MemLedger::new());
    let recorder: Rc<dyn Recorder> = Rc::new(LedgerRecorder::new(ledger.clone(), "s"));
    // `lire` est direct ; `lire_vite` et `ecrire` ne s'atteignent que par execute.
    let tb = ExecToolbox::new(Rc::new(Host), vec!["lire".into()], Budget::default()).unwrap();
    run_with(
        Rc::new(tb),
        vec![
            vec![
                call("1", "lire", json!({})),
                call(
                    "2",
                    "execute",
                    json!({"steps":[{"call":"lire_vite","args":{}},{"call":"ecrire","args":{}}]}),
                ),
            ],
            vec![call(
                "3",
                "execute",
                json!({"op":"call","name":"lire_vite","args":{}}),
            )],
        ],
        Some(recorder),
    );
    assert_eq!(
        stats(&ledger, "lire").unwrap().stats.uses,
        1,
        "appel direct"
    );
    assert_eq!(
        stats(&ledger, "lire_vite").unwrap().stats.uses,
        2,
        "pipeline + appel simple, une fois chacun"
    );
    assert_eq!(stats(&ledger, "ecrire").unwrap().stats.uses, 1);
    assert_eq!(
        stats(&ledger, "ecrire").unwrap().attested_ok,
        1,
        "l'écriture interne prouvée est attestée"
    );
    assert!(
        stats(&ledger, "execute").is_none(),
        "execute lui-même n'est pas un outil compté"
    );
}

#[test]
fn a_run_is_recorded_once_and_run_ids_are_scoped_by_session() {
    let ledger = Rc::new(MemLedger::new());
    // Deux sessions, le même `run-1` : deux runs distincts.
    ledger_run("a", &ledger, vec![vec![call("1", "lire", json!({}))]]);
    ledger_run("b", &ledger, vec![vec![call("1", "lire", json!({}))]]);
    assert_eq!(stats(&ledger, "lire").unwrap().stats.uses, 2);

    // Le même arrêt annoncé deux fois n'est compté qu'une fois.
    let recorder = LedgerRecorder::new(ledger.clone(), "a");
    let mut run = Run::new(Goal::new("g"), 4);
    run.record(Step::tool("lire", 1));
    run.finish(Stop::Done);
    block_on(recorder.stopped("run-9", &run, &Stop::Done));
    block_on(recorder.stopped("run-9", &run, &Stop::Done));
    assert_eq!(stats(&ledger, "lire").unwrap().stats.uses, 3);
}

// ── aucune valeur secrète persistée ───────────────────────────────────────────

#[test]
fn traces_are_masked_before_they_reach_the_ledger() {
    let secret = "sk-proj-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";
    let mut builder = TraceBuilder::new();
    assert!(
        builder
            .observe(&Event::ToolUse {
                id: "t1".into(),
                tool: "lire".into(),
                input: json!({"api_key": secret, "q": format!("Bearer {secret}")}),
            })
            .is_none()
    );
    let trace = builder
        .observe(&Event::ToolResult {
            id: "t1".into(),
            tool: "lire".into(),
            text: format!("la clé est {secret}"),
            refused: false,
            failed: false,
            failure: None,
            unchanged: false,
            before: String::new(),
            after: String::new(),
            ms: 3,
        })
        .expect("un résultat appairé donne une trace");
    assert_eq!(trace.tool(), "lire");
    assert_eq!(trace.fact(), StepFact::Ok, "une trace ne dit jamais Proven");

    let ledger = MemLedger::new();
    block_on(ledger.record_trace("s", &trace));
    let written = serde_json::to_string(&ledger.traces()).unwrap();
    assert!(!written.contains(secret), "secret persisté : {written}");
    assert!(written.contains("lire"));
}

// ── sans registre, rien ne change ─────────────────────────────────────────────

#[test]
fn without_a_ledger_the_system_brief_is_byte_identical() {
    let tours = || {
        vec![vec![call(
            "1",
            "execute",
            json!({"op":"search","query":"lire"}),
        )]]
    };
    let bare = run_with(exec(None), tours(), None);

    let ledger = Rc::new(MemLedger::new());
    // Le registre a des faits : ils ne doivent pas monter dans le brief système.
    ledger_run("s", &ledger, vec![vec![call("1", "ecrire", json!({}))]]);
    let with = run_with(exec(Some(ledger)), tours(), None);

    assert_eq!(bare[0].system(), with[0].system());
    assert_eq!(
        serde_json::to_string(&bare[0].tools().to_vec()).unwrap(),
        serde_json::to_string(&with[0].tools().to_vec()).unwrap(),
        "la surface annoncée est identique octet pour octet"
    );
}

#[test]
fn an_empty_ledger_renders_discovery_exactly_as_without_one() {
    let search = call("1", "execute", json!({"op":"search","query":"lire"}));
    let describe = call("2", "execute", json!({"op":"describe","name":"lire"}));
    let empty = exec(Some(Rc::new(MemLedger::new())));
    let none = exec(None);
    assert_eq!(block_on(none.call(&search)), block_on(empty.call(&search)));
    assert_eq!(
        block_on(none.call(&describe)),
        block_on(empty.call(&describe))
    );
}

// ── rendu dans execute search/describe ────────────────────────────────────────

#[test]
fn discovery_shows_counted_facts_and_breaks_ties_by_attested_successes() {
    let ledger = Rc::new(MemLedger::new());
    // `lire_vite` attesté (run prouvé), `lire` seulement Ok.
    ledger_run(
        "s",
        &ledger,
        vec![vec![
            call("1", "lire_vite", json!({})),
            call("2", "ecrire", json!({})),
        ]],
    );
    ledger_run("s2", &ledger, vec![vec![call("1", "lire", json!({}))]]);
    let tb = exec(Some(ledger));

    // Sans registre, `lire` vient avant `lire_vite` (ordre de surface).
    let bare = block_on(exec(None).call(&call(
        "1",
        "execute",
        json!({"op":"search","query":"lire notes"}),
    )));
    let bare = bare.structured.unwrap();
    assert_eq!(bare["tools"][0]["name"], "lire");

    let out = block_on(tb.call(&call(
        "1",
        "execute",
        json!({"op":"search","query":"lire notes"}),
    )));
    let out = out.structured.unwrap();
    assert_eq!(
        out["tools"][0]["name"], "lire_vite",
        "départagé par attested_ok"
    );
    assert_eq!(
        out["tools"][0]["usage"],
        json!({"uses":1,"ok":1,"attested_ok":1})
    );
    assert_eq!(
        out["tools"][1]["usage"],
        json!({"uses":1,"ok":1,"attested_ok":0})
    );

    let described = block_on(tb.call(&call(
        "2",
        "execute",
        json!({"op":"describe","name":"lire_vite"}),
    )));
    assert_eq!(
        described.structured.unwrap()["usage"],
        json!({"uses":1,"ok":1,"attested_ok":1})
    );
}

#[test]
fn relevance_still_wins_over_attested_successes() {
    let ledger = Rc::new(MemLedger::new());
    // `ecrire` très attesté, mais la requête vise « lire » : il ne passe pas devant.
    for session in ["a", "b", "c"] {
        ledger_run(session, &ledger, vec![vec![call("1", "ecrire", json!({}))]]);
    }
    let out = block_on(exec(Some(ledger)).call(&call(
        "1",
        "execute",
        json!({"op":"search","query":"lire"}),
    )));
    let names: Vec<_> = out.structured.unwrap()["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    assert!(!names.contains(&"ecrire".to_string()));
}
