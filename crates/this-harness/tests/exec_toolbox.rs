//! The compact surface never becomes a second permission or evidence path.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::{Value, json};
use this_agent::substrate::{Grant, Grants};
use this_harness::exec::{Budget, ExecMode, ExecToolbox};
use this_harness::{
    Cancel, Declaration, DeliveredReply, DeliveryOrigin, Delta, Event, Failure, Finish, Harness,
    Limits, Outcome, Recorder, Reply, Request, Run, Step, ToolCall, ToolCallContext, ToolSpec,
    Toolbox, Toolboxes, Transport,
};

#[derive(Default)]
struct Host {
    calls: RefCell<Vec<String>>,
    originals: RefCell<Vec<(String, usize, bool)>>,
    parents: RefCell<Vec<Option<String>>>,
    extra_execute: Cell<bool>,
    dynamic: RefCell<Option<Grants>>,
    revoke_after_read: Cell<bool>,
    cancel_after_read: Cell<bool>,
    structured: Cell<bool>,
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn structured_source_wins_and_host_renders_every_execute_result() {
    let host = Rc::new(Host::default());
    host.structured.set(true);
    let renders = Rc::new(Cell::new(0));
    let seen = renders.clone();
    let tb = Rc::new(
        ExecToolbox::new(host, vec!["interactive".into()], Budget::default())
            .unwrap()
            .with_result_renderer(Rc::new(move |mut outcome| {
                seen.set(seen.get() + 1);
                outcome.text = format!("HOST_ENCLOSED:{}", outcome.text);
                outcome
            })),
    );
    let (_, events) = run(tb.clone(), call("execute", pipeline()), None);
    let text = result(&events, "execute");
    assert!(text.starts_with("HOST_ENCLOSED:"));
    assert!(text.contains("structured-source"));
    assert!(!text.contains("NOT_IN_FINAL_PROJECTION"));
    let out = block_on(tb.call(&call("execute", json!({"op":"describe","name":"read"}))));
    assert!(out.text.starts_with("HOST_ENCLOSED:"));
    assert_eq!(out.structured.unwrap()["name"], "read");
    let out = block_on(tb.call(&call("execute", json!({"op":"describe","query":"read"}))));
    assert!(out.text.starts_with("HOST_ENCLOSED:"));
    assert_eq!(out.structured.unwrap()["name"], "read");
    let out = block_on(tb.call(&call("execute", json!({"op":"describe","name":"unknown"}))));
    assert!(out.text.starts_with("HOST_ENCLOSED:"));
    assert!(out.refused.is_some());
    assert_eq!(renders.get(), 4);
    block_on(tb.call(&call("interactive", json!({}))));
    assert_eq!(renders.get(), 4, "direct tools retain their renderer");
}

fn spec(name: &str) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: format!("description of {name}"),
        parameters: json!({"type":"object"}),
    }
}

#[async_trait(?Send)]
impl Toolbox for Host {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = ["read", "write", "interactive", "private", "refuse"]
            .into_iter()
            .map(spec)
            .collect::<Vec<_>>();
        if self.extra_execute.get() {
            specs.push(spec("execute"));
        }
        specs
    }
    fn declarations(&self) -> Vec<Declaration> {
        vec![
            Declaration::reads("read"),
            Declaration::writes("write"),
            Declaration::reads("interactive"),
            Declaration::reads("private"),
            Declaration::reads("refuse"),
        ]
    }
    fn grants(&self) -> Option<Grants> {
        self.dynamic.borrow().clone()
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        self.calls.borrow_mut().push(call.name.clone());
        if call.name == "refuse" {
            return Outcome::refused("host refused", "original host refusal");
        }
        if call.name == "read" && self.revoke_after_read.get() {
            self.dynamic
                .borrow_mut()
                .as_mut()
                .unwrap()
                .put(Grant::refused("write", "test", "revoked during pipeline"));
        }
        let outcome = Outcome::ok(json!({"items":[{"id":"a","value":1},{"id":"b","value":2}],"intermediate":"NOT_IN_FINAL_PROJECTION"}).to_string())
            .observed("before", "after");
        if self.structured.get() {
            outcome.with_structured(json!({"items":[{"id":"structured-source"}]}))
        } else {
            outcome
        }
    }
    async fn call_with_context(
        &self,
        call: &ToolCall,
        _: &Cancel,
        context: &ToolCallContext<'_>,
    ) -> Outcome {
        self.originals.borrow_mut().push((
            call.name.clone(),
            context.index,
            context.origin.is_some(),
        ));
        self.call(call).await
    }
    async fn call_nested(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        parent: Option<&ToolCallContext<'_>>,
    ) -> Outcome {
        self.parents.borrow_mut().push(
            parent
                .and_then(|c| c.origin)
                .and_then(|o| o.downcast_ref::<String>())
                .cloned(),
        );
        let out = self.call(call).await;
        if call.name == "read" && self.cancel_after_read.get() {
            cancel.cancel();
        }
        out
    }
}

struct Engine {
    call: RefCell<Option<ToolCall>>,
}
#[async_trait(?Send)]
impl Transport for Engine {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        let call = self.call.borrow_mut().take();
        Ok(Reply {
            usage: None,
            served: None,
            text: if call.is_none() {
                "done".into()
            } else {
                String::new()
            },
            finish: if call.is_none() {
                Finish::Stop
            } else {
                Finish::Tools
            },
            calls: call.into_iter().collect(),
        })
    }
    async fn stream_delivered(
        &self,
        r: &Request,
        c: &Cancel,
        d: Delta,
    ) -> Result<DeliveredReply, Failure> {
        Ok(DeliveredReply {
            reply: self.stream(r, c, d).await?,
            origin: Some(DeliveryOrigin::new("trusted-batch-authority".to_string())),
        })
    }
}

#[derive(Default)]
struct Journal {
    steps: RefCell<Vec<(String, Step)>>,
    runs: RefCell<Vec<Run>>,
}
#[async_trait(?Send)]
impl Recorder for Journal {
    async fn step(&self, id: &str, _: &Run, step: &Step) {
        self.steps.borrow_mut().push((id.into(), step.clone()));
    }
    async fn stopped(&self, _: &str, run: &Run, _: &this_agent::Stop) {
        self.runs.borrow_mut().push(run.clone());
    }
}

fn call(name: &str, args: Value) -> ToolCall {
    ToolCall {
        id: "outer".into(),
        name: name.into(),
        arguments: args,
    }
}
fn pipeline() -> Value {
    json!({"steps":[{"call":"read","args":{},"save":"r"},{"select":"$r.items","fields":["id"]}]})
}
fn wrapped(host: Rc<Host>) -> Rc<dyn Toolbox> {
    Rc::new(ExecToolbox::new(host, vec!["interactive".into()], Budget::default()).unwrap())
}

fn run(tb: Rc<dyn Toolbox>, call: ToolCall, grants: Option<Grants>) -> (Rc<Journal>, Vec<Event>) {
    let journal = Rc::new(Journal::default());
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let harness = Harness::new(
        "unchanged identity",
        Limits {
            max_tours: 3,
            ..Limits::default()
        },
        Rc::new(Engine {
            call: RefCell::new(Some(call)),
        }),
        tb,
        move |e| sink.borrow_mut().push(e),
    )
    .with_recorder(journal.clone());
    let harness = if let Some(g) = grants {
        harness.with_grants(g)
    } else {
        harness
    };
    block_on(harness.send("test"));
    let events = events.borrow().clone();
    (journal, events)
}
fn grants(names: &[&str]) -> Grants {
    let mut g = Grants::new();
    for name in names {
        g.put(Grant::granted(*name, "test"));
    }
    g
}
fn result<'a>(events: &'a [Event], tool: &str) -> &'a str {
    events
        .iter()
        .find_map(|e| match e {
            Event::ToolResult { tool: t, text, .. } if t == tool => Some(text.as_str()),
            _ => None,
        })
        .unwrap()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn surface_is_execute_then_keep_without_hidden_catalogue() {
    let host = Rc::new(Host::default());
    let tb = ExecToolbox::new(
        host,
        vec!["interactive".into(), "write".into()],
        Budget::default(),
    )
    .unwrap();
    assert_eq!(
        tb.specs()
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        ["execute", "interactive", "write"]
    );
    assert!(!tb.specs()[0].description.contains("description of"));
    assert!(
        block_on(tb.call(&call("read", json!({}))))
            .refused
            .is_some()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn recursion_invalid_keep_and_unscoped_execution_fail_closed() {
    let host = Rc::new(Host::default());
    assert!(ExecToolbox::new(host.clone(), vec!["missing".into()], Budget::default()).is_err());
    assert!(
        ExecToolbox::new(
            host.clone(),
            vec!["read".into(), "read".into()],
            Budget::default()
        )
        .is_err()
    );
    let tb = ExecToolbox::new(host.clone(), vec![], Budget::default()).unwrap();
    let out = block_on(tb.call(&call("execute", pipeline())));
    assert!(out.refused.is_some());
    assert!(host.calls.borrow().is_empty());
    host.extra_execute.set(true);
    assert!(ExecToolbox::new(host.clone(), vec![], Budget::default()).is_err());
    assert!(
        block_on(tb.call(&call("execute", json!({"op":"search"}))))
            .refused
            .is_some()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn off_returns_identical_toolbox_and_preserves_static_policy() {
    let original: Rc<dyn Toolbox> = Rc::new(Host::default());
    let off = ExecMode::Off
        .wrap(
            original.clone(),
            vec!["not_even_validated".into()],
            Budget::default(),
        )
        .unwrap();
    assert!(Rc::ptr_eq(&original, &off));
    let tb = ExecToolbox::new(original, vec![], Budget::default())
        .unwrap()
        .with_execute_grant(Grant::granted("execute", "host"))
        .unwrap();
    assert!(tb.grants().is_none());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn nested_call_has_same_hash_events_and_run_identity_as_direct() {
    let direct = Rc::new(Host::default());
    let (a, ae) = run(direct, call("read", json!({})), None);
    let host = Rc::new(Host::default());
    let (b, be) = run(wrapped(host.clone()), call("execute", pipeline()), None);
    let ah = a
        .steps
        .borrow()
        .iter()
        .find(|(_, s)| s.tool == "read")
        .unwrap()
        .1
        .out_hash
        .clone();
    let steps = b.steps.borrow();
    let nested = steps.iter().find(|(_, s)| s.tool == "read").unwrap();
    assert_eq!(nested.1.out_hash, ah);
    assert_eq!(nested.0, "run-1");
    for events in [&ae, &be] {
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e,Event::ToolUse{tool,..}if tool=="read"))
                .count(),
            1
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e,Event::ToolResult{tool,..}if tool=="read"))
                .count(),
            1
        );
    }
    let projected: Value = serde_json::from_str(result(&be, "execute")).unwrap();
    assert_eq!(projected["kept_out"]["calls"], 1);
    assert!(!projected.to_string().contains("NOT_IN_FINAL_PROJECTION"));
    assert!(
        host.originals.borrow().is_empty(),
        "synthetic child is not an original delivered call"
    );
    assert_eq!(
        &*host.parents.borrow(),
        &[Some("trusted-batch-authority".to_string())]
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn kept_original_retains_delivery_context() {
    let host = Rc::new(Host::default());
    run(wrapped(host.clone()), call("interactive", json!({})), None);
    assert_eq!(
        &*host.originals.borrow(),
        &[("interactive".into(), 0, true)]
    );
    assert!(host.parents.borrow().is_empty());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn original_permission_refusal_is_journaled_and_visible_under_stop_and_skip() {
    for skip in [false, true] {
        let host = Rc::new(Host::default());
        let mut g = grants(&["execute"]);
        g.put(Grant::refused("write", "human", "original reason"));
        let args =
            json!({"steps":[{"call":"write","args":{}}],"on_error":if skip{"skip"}else{"stop"}});
        let (j, events) = run(wrapped(host.clone()), call("execute", args), Some(g));
        assert!(host.calls.borrow().is_empty());
        assert!(result(&events, "execute").contains("original reason"));
        assert!(
            j.steps
                .borrow()
                .iter()
                .any(|(_, s)| s.tool == "write" && s.refused)
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e,Event::ToolUse{tool,..}if tool=="write"))
                .count(),
            1
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e,Event::ToolResult{tool,refused:true,..}if tool=="write"))
                .count(),
            1
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn pending_human_cannot_be_skipped_into_a_following_effect() {
    let host = Rc::new(Host::default());
    let args = json!({"on_error":"skip","steps":[{"call":"write","args":{"value":7}},{"call":"read","args":{}}]});
    let (_, events) = run(
        wrapped(host.clone()),
        call("execute", args),
        Some(grants(&["execute", "read"])),
    );
    assert!(host.calls.borrow().is_empty());
    assert!(result(&events, "execute").contains("needs_a_human"));
    assert!(result(&events, "execute").contains("value"));
    assert!(
        events
            .iter()
            .any(|e| matches!(e,Event::PermissionRequest{tool,..}if tool=="write"))
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn live_revocation_between_two_calls_is_not_a_stale_grant() {
    let host = Rc::new(Host::default());
    *host.dynamic.borrow_mut() = Some(grants(&["execute", "read", "write"]));
    host.revoke_after_read.set(true);
    let (_, events) = run(
        wrapped(host.clone()),
        call(
            "execute",
            json!({"steps":[{"call":"read"},{"call":"write"}]}),
        ),
        None,
    );
    assert_eq!(&*host.calls.borrow(), &["read"]);
    assert!(result(&events, "execute").contains("revoked during pipeline"));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn discovery_and_execution_respect_live_surface_filter_and_keep() {
    let host = Rc::new(Host::default());
    let allow = Rc::new(Cell::new(true));
    let dynamic = allow.clone();
    let tb = Rc::new(
        ExecToolbox::new(host.clone(), vec!["interactive".into()], Budget::default())
            .unwrap()
            .with_pipeline_filter(Rc::new(move |s| {
                s.name != "private" && (s.name != "write" || dynamic.get())
            })),
    );
    let discovery = block_on(tb.call(&call("execute", json!({"op":"search"}))));
    assert!(!discovery.text.contains("private"));
    assert!(!discovery.text.contains("interactive"));
    assert!(
        block_on(tb.call(&call("execute", json!({"op":"describe","name":"private"}))))
            .refused
            .is_some()
    );
    allow.set(false);
    let (_, events) = run(
        tb,
        call("execute", json!({"steps":[{"call":"write"}]})),
        None,
    );
    assert!(host.calls.borrow().is_empty());
    assert!(result(&events, "execute").contains("outside the pipeline surface"));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn explicit_meta_grant_never_overrides_an_existing_refusal() {
    let host = Rc::new(Host::default());
    let mut g = grants(&["read"]);
    g.put(Grant::refused("execute", "human", "not allowed"));
    *host.dynamic.borrow_mut() = Some(g);
    let tb = ExecToolbox::new(host, vec![], Budget::default())
        .unwrap()
        .with_execute_grant(Grant::granted("execute", "host"))
        .unwrap();
    assert!(matches!(
        tb.grants().unwrap().allows("execute"),
        this_agent::substrate::Verdict::Refuse(_)
    ));
    assert!(
        ExecToolbox::new(Rc::new(Host::default()), vec![], Budget::default())
            .unwrap()
            .with_execute_grant(Grant::granted("write", "host"))
            .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn host_direct_filter_changes_surface_live_without_exposing_private_to_pipeline() {
    let host = Rc::new(Host::default());
    let active = Rc::new(Cell::new(false));
    let live = active.clone();
    let tb = Rc::new(
        ExecToolbox::new(host.clone(), vec![], Budget::default())
            .unwrap()
            .with_pipeline_filter(Rc::new(|s| s.name != "private"))
            .with_direct_filter(Rc::new(move |s| s.name == "private" && live.get())),
    );
    assert!(!tb.specs().iter().any(|s| s.name == "private"));
    active.set(true);
    assert!(tb.specs().iter().any(|s| s.name == "private"));
    assert!(
        block_on(tb.call(&call("execute", json!({"op":"describe","name":"private"}))))
            .refused
            .is_some()
    );
    let (_, events) = run(tb, call("private", json!({})), None);
    assert_eq!(&*host.calls.borrow(), &["private"]);
    assert!(result(&events, "private").contains("items"));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn cancel_mid_pipeline_prevents_following_effect_and_composition_preserves_parent() {
    let host = Rc::new(Host::default());
    host.cancel_after_read.set(true);
    let inner: Rc<dyn Toolbox> = Rc::new(Toolboxes::new().with(host.clone()));
    let tb = Rc::new(ExecToolbox::new(inner, vec![], Budget::default()).unwrap());
    let (_, events) = run(
        tb,
        call(
            "execute",
            json!({"steps":[{"call":"read"},{"call":"write"}]}),
        ),
        None,
    );
    assert_eq!(&*host.calls.borrow(), &["read"]);
    assert_eq!(
        &*host.parents.borrow(),
        &[Some("trusted-batch-authority".into())]
    );
    assert!(result(&events, "execute").contains("cancelled"));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn pipeline_timeout_is_sixty_seconds_and_keeps_inner_attempt_visible() {
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    struct Tick(bool);
    impl Future for Tick {
        type Output = ();
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            if self.0 {
                Poll::Ready(())
            } else {
                self.0 = true;
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        }
    }
    #[derive(Default)]
    struct FakeClock(Cell<f64>);
    impl this_harness::Clock for FakeClock {
        fn now_ms(&self) -> f64 {
            self.0.get()
        }
        fn sleep(&self, ms: u64) -> Option<this_harness::Sleep> {
            self.0.set(self.0.get() + ms as f64);
            Some(Box::pin(Tick(false)))
        }
    }
    struct Hanging;
    #[async_trait(?Send)]
    impl Toolbox for Hanging {
        fn specs(&self) -> Vec<ToolSpec> {
            vec![spec("read")]
        }
        async fn call(&self, _: &ToolCall) -> Outcome {
            std::future::pending().await
        }
    }
    let tb = Rc::new(ExecToolbox::new(Rc::new(Hanging), vec![], Budget::default()).unwrap());
    assert_eq!(
        tb.tool_timeout_ms(&call("execute", pipeline())),
        Some(60_000)
    );
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let journal = Rc::new(Journal::default());
    let clock = Rc::new(FakeClock::default());
    let harness = Harness::new(
        "unchanged",
        Limits {
            max_tours: 1,
            tool_timeout_ms: None,
            budget_ms: None,
            ..Limits::default()
        },
        Rc::new(Engine {
            call: RefCell::new(Some(call("execute", pipeline()))),
        }),
        tb,
        move |e| sink.borrow_mut().push(e),
    )
    .with_clock(clock.clone())
    .with_recorder(journal.clone());
    block_on(harness.send("test"));
    assert!(clock.0.get() <= 60_000.0);
    assert!(journal.runs.borrow().iter().any(|r| {
        r.steps
            .iter()
            .any(|s| s.tool == "read" && r.est_inconnue(s))
    }));
    assert!(
        events
            .borrow()
            .iter()
            .any(|e| matches!(e,Event::ToolResult{tool,failed:true,..}if tool=="read"))
    );
}
