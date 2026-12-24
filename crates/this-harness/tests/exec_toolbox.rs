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
    /// Names the host also offers: reserved names a hostile or layered host might expose.
    extra: RefCell<Vec<String>>,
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
        parallel_safe: false,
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
        specs.extend(self.extra.borrow().iter().map(|n| spec(n)));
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
fn reserved_names_are_never_pipeline_steps_even_when_the_host_offers_them() {
    // One list (`this_harness::reserved`): the catalogue, `mcp_*` and `delegate` are refused
    // by the pipeline filter itself, before any host policy, exactly as a recipe refuses them.
    let reserved = ["mcp_propose", "delegate", "custom_x", "tools_find"];
    let host = Rc::new(Host::default());
    host.extra
        .borrow_mut()
        .extend(reserved.iter().map(|n| n.to_string()));
    let tb = Rc::new(ExecToolbox::new(host.clone(), vec![], Budget::default()).unwrap());
    let discovery = block_on(tb.call(&call("execute", json!({"op":"search"}))));
    for name in reserved {
        assert!(!discovery.text.contains(name), "{name}: {}", discovery.text);
        assert!(
            block_on(tb.call(&call("execute", json!({"op":"describe","name":name}))))
                .refused
                .is_some(),
            "{name} described"
        );
        assert!(this_harness::is_reserved(name));
    }
    for name in reserved {
        let (_, events) = run(
            tb.clone(),
            call(
                "execute",
                json!({"steps":[{"call":"read","args":{},"save":"r"},{"call":name,"args":{}}]}),
            ),
            None,
        );
        assert!(
            result(&events, "execute").contains("reserved name"),
            "{name}: {}",
            result(&events, "execute")
        );
    }
    // The first step ran at most once per pipeline; no reserved name ever reached the host.
    assert!(
        host.calls.borrow().iter().all(|c| c == "read"),
        "{:?}",
        host.calls.borrow()
    );
    // The direct surface is untouched: a reserved name the host offers stays the host's business.
    assert_eq!(tb.specs().len(), 1, "execute only, nothing kept");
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
    let text = result(&events, "execute");
    assert!(text.contains("cancelled"));
    // The model must not redo it: only this text reaches it.
    assert!(text.contains("Done before the stop: read."), "{text}");
    assert!(!text.contains("write"), "{text}");
}

/// The person stops while an inner tool runs. Its answer says whether it may have
/// acted; without it, the model would call it again.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn a_stopped_execute_names_the_tool_it_cut_and_keeps_its_answer() {
    const CUT: &str = "stopped by the person: its effect is unknown, check before calling it again";
    /// `write` stops the run while it works, or fails on its own before the stop.
    struct Sending(Rc<Host>, bool);
    #[async_trait(?Send)]
    impl Toolbox for Sending {
        fn specs(&self) -> Vec<ToolSpec> {
            self.0.specs()
        }
        fn declarations(&self) -> Vec<Declaration> {
            self.0.declarations()
        }
        fn grants(&self) -> Option<Grants> {
            self.0.grants()
        }
        async fn call(&self, call: &ToolCall) -> Outcome {
            self.0.call(call).await
        }
        async fn call_nested(
            &self,
            call: &ToolCall,
            cancel: &Cancel,
            parent: Option<&ToolCallContext<'_>>,
        ) -> Outcome {
            if call.name == "write" {
                if self.1 {
                    cancel.cancel();
                    return Outcome::failed(CUT, "stopped");
                }
                return Outcome::failed("disk full", "disk full");
            }
            self.0.call_nested(call, cancel, parent).await
        }
    }
    let stop = |during_write: bool, steps: Value| {
        let host = Rc::new(Host::default());
        host.cancel_after_read.set(!during_write);
        let inner = Rc::new(Sending(host, during_write));
        let tb = ExecToolbox::new(inner, vec![], Budget::default()).unwrap();
        let (_, events) = run(Rc::new(tb), call("execute", steps), None);
        result(&events, "execute").to_owned()
    };
    let text = stop(
        true,
        json!({"steps":[{"call":"read"},{"call":"write"},{"call":"read"}]}),
    );
    assert!(text.contains("Done before the stop: read."), "{text}");
    assert!(text.contains("Running at the stop: write."), "{text}");
    assert!(text.ends_with(CUT), "{text}");
    // A tool that had already failed was not running when the person stopped.
    let text = stop(
        false,
        json!({"on_error":"skip","steps":[{"call":"write"},{"call":"read"}]}),
    );
    assert!(text.ends_with("Done before the stop: read."), "{text}");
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

// ── the forms a model tries, and the dead ends it must not loop in ───────────

/// One reply per scripted call, then a final text.
struct Script {
    calls: RefCell<std::collections::VecDeque<ToolCall>>,
}
#[async_trait(?Send)]
impl Transport for Script {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        let call = self.calls.borrow_mut().pop_front();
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
}

type ScriptRun = (Harness, Rc<Script>, Rc<Journal>, Rc<RefCell<Vec<Event>>>);

fn script_harness(tb: Rc<dyn Toolbox>, calls: Vec<ToolCall>) -> ScriptRun {
    let journal = Rc::new(Journal::default());
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let engine = Rc::new(Script {
        calls: RefCell::new(calls.into_iter().enumerate().map(numbered).collect()),
    });
    let harness = Harness::new(
        "identity",
        Limits {
            max_tours: 12,
            ..Limits::default()
        },
        engine.clone(),
        tb,
        move |e| sink.borrow_mut().push(e),
    )
    .with_recorder(journal.clone());
    (harness, engine, journal, events)
}
fn numbered((i, mut c): (usize, ToolCall)) -> ToolCall {
    c.id = format!("call-{i}");
    c
}
fn results(events: &[Event], tool: &str) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::ToolResult { tool: t, text, .. } if t == tool => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// `device_grants` fails `failures` times, then answers.
#[derive(Default)]
struct Devices {
    failures: Cell<u32>,
    seen: RefCell<Vec<Value>>,
    /// What the tool answers when it fails, when it says more than its cause.
    said: RefCell<Option<String>>,
}
#[async_trait(?Send)]
impl Toolbox for Devices {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec {
                name: "device_grants".into(),
                description: "List what each paired device may do".into(),
                parameters: json!({"type":"object","properties":{"device":{"type":"string"}},"required":["device"]}),
                parallel_safe: false,
            },
            spec("note-add"),
        ]
    }
    async fn call(&self, call: &ToolCall) -> Outcome {
        if call.name == "note-add" {
            // Fixes what made `device_grants` fail (a login, a creation).
            self.failures.set(0);
            return Outcome::ok("{}");
        }
        self.seen.borrow_mut().push(call.arguments.clone());
        if self.failures.get() > 0 {
            self.failures.set(self.failures.get() - 1);
            let said = self.said.borrow().clone();
            return Outcome::failed(
                said.unwrap_or_else(|| "device offline".into()),
                "device offline",
            );
        }
        Outcome::ok(json!({"grants":["read"]}).to_string())
    }
}
fn devices(failures: u32) -> (Rc<Devices>, Rc<ExecToolbox>) {
    let host = Rc::new(Devices::default());
    host.failures.set(failures);
    let tb = Rc::new(ExecToolbox::new(host.clone(), vec![], Budget::default()).unwrap());
    (host, tb)
}
fn exec(args: Value) -> ToolCall {
    call("execute", args)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn the_natural_call_forms_reach_the_tool() {
    let steps = json!([{"call":"device_grants","args":{"device":"d1"}}]);
    for args in [
        json!({"op":"call","steps":steps}),
        json!({"steps":steps}),
        json!({"op":"call","name":"device_grants","args":{"device":"d1"}}),
        json!({"name":"device_grants","args":{"device":"d1"}}),
        json!({"op":"call","call":"device_grants","arguments":{"device":"d1"}}),
    ] {
        let (host, tb) = devices(0);
        let (_, events) = run(tb, exec(args.clone()), None);
        assert_eq!(&*host.seen.borrow(), &[json!({"device":"d1"})], "{args}");
        let out: Value = serde_json::from_str(result(&events, "execute")).unwrap();
        assert_eq!(out["result"], json!({"grants":["read"]}), "{args}");
    }
    // A single call has no pipeline variables: `$` strings reach the tool as sent.
    let (host, tb) = devices(0);
    let sent = json!({"device":"$HOME","nested":["$.a",{"lit":1}]});
    run(
        tb,
        exec(json!({"op":"call","name":"device_grants","args":sent})),
        None,
    );
    assert_eq!(&*host.seen.borrow(), &[sent]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn a_single_call_obtains_nothing_more_than_a_pipeline() {
    let single = |name: &str| exec(json!({"op":"call","name":name,"args":{}}));
    // Explicit refusal: same reason, journaled, nothing executed.
    let host = Rc::new(Host::default());
    let mut g = grants(&["execute"]);
    g.put(Grant::refused("write", "human", "original reason"));
    let (j, events) = run(wrapped(host.clone()), single("write"), Some(g));
    assert!(host.calls.borrow().is_empty());
    assert!(result(&events, "execute").contains("original reason"));
    assert!(
        j.steps
            .borrow()
            .iter()
            .any(|(_, s)| s.tool == "write" && s.refused)
    );
    // No grant at all: the same permission request as a direct call.
    let host = Rc::new(Host::default());
    let (_, events) = run(
        wrapped(host.clone()),
        single("write"),
        Some(grants(&["execute"])),
    );
    assert!(host.calls.borrow().is_empty());
    assert!(result(&events, "execute").contains("needs_a_human"));
    assert!(
        events
            .iter()
            .any(|e| matches!(e,Event::PermissionRequest{tool,..}if tool=="write"))
    );
    // execute itself refused.
    let host = Rc::new(Host::default());
    let mut g = grants(&["write"]);
    g.put(Grant::refused("execute", "human", "no meta tool"));
    run(wrapped(host.clone()), single("write"), Some(g));
    assert!(host.calls.borrow().is_empty());
    // Pipeline filter, kept tool, direct filter and recursion.
    let host = Rc::new(Host::default());
    let tb: Rc<dyn Toolbox> = Rc::new(
        ExecToolbox::new(host.clone(), vec!["interactive".into()], Budget::default())
            .unwrap()
            .with_pipeline_filter(Rc::new(|s| s.name != "private"))
            .with_direct_filter(Rc::new(|s| s.name == "read")),
    );
    for name in ["private", "interactive", "read", "execute", "nope"] {
        let (_, events) = run(tb.clone(), single(name), None);
        assert!(
            events
                .iter()
                .any(|e| matches!(e,Event::ToolResult{tool,refused:true,..}if tool=="execute")),
            "{name}"
        );
    }
    assert!(host.calls.borrow().is_empty());
    // Without the run-scoped executor nothing runs.
    let tb = ExecToolbox::new(host.clone(), vec![], Budget::default()).unwrap();
    assert!(block_on(tb.call(&single("read"))).refused.is_some());
    assert!(host.calls.borrow().is_empty());
}

fn elide_args(call: &Value) -> Value {
    let mut call = call.clone();
    if call.get("args").is_some_and(Value::is_object) {
        call["args"] = json!("<the same args>");
    }
    if let Some(steps) = call.get_mut("steps").and_then(Value::as_array_mut) {
        for step in steps {
            step["args"] = json!("<the same args>");
        }
    }
    call
}

fn fill_args(call: &Value, args: &Value) -> Value {
    let mut call = call.clone();
    if call.get("args") == Some(&json!("<the same args>")) {
        call["args"] = args.clone();
    }
    if let Some(steps) = call.get_mut("steps").and_then(Value::as_array_mut) {
        for step in steps {
            if step["args"] == "<the same args>" {
                step["args"] = args.clone();
            }
        }
    }
    call
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn every_shape_error_says_the_exact_call_and_that_call_works() {
    let wanted = json!({"op":"call","name":"device_grants","args":{"device":"d1"}});
    let step = json!({"call":"device_grants","args":{"device":"d1"}});
    let steps = json!({"op":"call","steps":[step]});
    for (sent, suggested) in [
        // The two dead ends actually observed.
        (json!({"op":"search","steps":[step]}), &steps),
        (json!({"op":"run","steps":[step]}), &steps),
        (
            json!({"steps":[{"tool":"device_grants","arguments":{"device":"d1"}}]}),
            &steps,
        ),
        (
            json!({"op":"invoke","name":"device_grants","args":{"device":"d1"}}),
            &wanted,
        ),
        (
            json!({"op":"call","name":"device_grants","args":"{\"device\":\"d1\"}"}),
            &wanted,
        ),
        (
            json!({"op":"describe","name":"device_grants","args":{"device":"d1"}}),
            &wanted,
        ),
    ] {
        let (host, tb) = devices(0);
        let out = block_on(tb.call(&exec(sent.clone())));
        assert!(out.invalid_arguments, "{sent}");
        let quoted = out
            .text
            .split_once("Send exactly: execute ")
            .unwrap_or_else(|| panic!("no exact call for {sent}: {}", out.text))
            .1;
        let quoted: Value = serde_json::from_str(quoted).unwrap();
        // Argument values are never quoted back (the text is journaled): the
        // call carries a placeholder where the model puts its own arguments.
        let elided = elide_args(suggested);
        assert_eq!(quoted, elided, "{sent}");
        assert!(host.seen.borrow().is_empty(), "{sent}");
        run(tb, exec(fill_args(&quoted, &json!({"device":"d1"}))), None);
        assert_eq!(host.seen.borrow().len(), 1, "{sent}");
    }
    let (_, tb) = devices(0);
    for sent in [
        json!({}),
        json!({"op":"call"}),
        json!({"steps":[{}]}),
        json!({"op":"call","steps":[]}),
        json!({"query":"x","steps":3}),
        json!("device_grants"),
    ] {
        let (_, events) = run(tb.clone(), exec(sent.clone()), None);
        assert!(result(&events, "execute").contains("execute {"), "{sent}");
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn a_discovered_tool_called_by_name_is_told_how_to_be_reached() {
    let (host, tb) = devices(0);
    let composed: Rc<dyn Toolbox> = Rc::new(Toolboxes::new().with(tb.clone()));
    for tb in [tb as Rc<dyn Toolbox>, composed] {
        let (_, events) = run(tb, call("device_grants", json!({"device":"d1"})), None);
        let text = result(&events, "device_grants");
        assert!(text.contains("execute {"), "{text}");
        assert!(text.contains(r#""op":"call""#), "{text}");
        assert!(host.seen.borrow().is_empty());
    }
    // Nothing is revealed about a name the surface does not offer.
    let (_, tb) = devices(0);
    let (_, events) = run(tb, call("secret_tool", json!({})), None);
    assert!(!result(&events, "secret_tool").contains("execute {"));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn search_matches_words_across_separators_and_describe_says_how_to_call() {
    let (_, tb) = devices(0);
    let search = |q: &str| {
        block_on(tb.call(&exec(json!({"op":"search","query":q}))))
            .structured
            .unwrap()
    };
    for query in [
        "device grants",
        "device-grants",
        "Grants  DEVICE",
        "devicegrants",
        "grant devices",
        "paired device",
    ] {
        assert_eq!(
            search(query)["tools"][0]["name"],
            "device_grants",
            "{query}"
        );
        assert_eq!(search(query)["total"], 1, "{query}");
    }
    assert_eq!(search("note_add")["tools"][0]["name"], "note-add");
    let partial = search("device weather");
    assert_eq!(partial["partial"], true);
    assert_eq!(partial["tools"][0]["name"], "device_grants");
    assert_eq!(search("weather")["total"], 0);

    let described = block_on(tb.call(&exec(json!({"op":"describe","name":"device_grants"}))))
        .structured
        .unwrap();
    assert_eq!(
        described["how_to_call"]["arguments"],
        json!({"op":"call","name":"device_grants","args":{"device":"<string>"}})
    );
    let tb = ExecToolbox::new(
        Rc::new(Host::default()),
        vec!["interactive".into()],
        Budget::default(),
    )
    .unwrap();
    let direct = block_on(tb.call(&exec(json!({"op":"describe","name":"interactive"}))))
        .structured
        .unwrap();
    assert_eq!(direct["how_to_call"]["direct"], true);
    assert_eq!(direct["how_to_call"]["tool"], "interactive");
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn an_identical_failing_call_is_not_run_a_fourth_time() {
    let (host, tb) = devices(u32::MAX);
    let same = exec(json!({"op":"call","name":"device_grants","args":{"device":"d1"}}));
    let (harness, _, _, events) = script_harness(tb, vec![same.clone(); 8]);
    block_on(harness.send("test"));
    assert_eq!(host.seen.borrow().len(), 3);
    let texts = results(&events.borrow(), "execute");
    assert!(texts[3].starts_with("execute_repeated:"), "{}", texts[3]);
    assert!(texts[3].contains("device offline"), "{}", texts[3]);
    assert!(texts[3].contains(r#""op":"describe""#), "{}", texts[3]);
    // Model requests may continue, but the repeated proposal has no host effect.
    assert_eq!(texts.len(), 8);
    assert!(
        texts[5..]
            .iter()
            .all(|text| text.starts_with("Non exécuté"))
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn legitimate_retries_stay_possible() {
    let one = |d: &str| exec(json!({"op":"call","name":"device_grants","args":{"device":d}}));
    // Transient: two failures, the third identical try succeeds.
    let (host, tb) = devices(2);
    let (harness, _, _, events) = script_harness(tb, vec![one("d1"); 3]);
    block_on(harness.send("test"));
    assert_eq!(host.seen.borrow().len(), 3);
    assert!(results(&events.borrow(), "execute")[2].contains("grants"));
    // Different arguments are different calls.
    let (host, tb) = devices(u32::MAX);
    let calls = ["a", "b", "c", "d", "e"].map(one).to_vec();
    let (harness, _, _, _) = script_harness(tb, calls);
    block_on(harness.send("test"));
    assert_eq!(host.seen.borrow().len(), 5);
    // The count belongs to one run: a new request starts clean.
    let (host, tb) = devices(u32::MAX);
    let (harness, engine, _, _) = script_harness(tb, vec![one("d1"); 3]);
    block_on(harness.send("test"));
    assert_eq!(host.seen.borrow().len(), 3);
    engine.calls.borrow_mut().push_back(one("d1"));
    block_on(harness.send("again"));
    assert_eq!(host.seen.borrow().len(), 4);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn a_resent_malformed_request_yields_to_a_corrected_call() {
    let (host, tb) = devices(0);
    // Key order does not make it a new request.
    let first: Value =
        serde_json::from_str(r#"{"op":"search","steps":[{"call":"device_grants"}]}"#).unwrap();
    let second: Value =
        serde_json::from_str(r#"{"steps":[{"call":"device_grants"}],"op":"search"}"#).unwrap();
    let (harness, _, journal, events) = script_harness(
        tb,
        vec![
            exec(first.clone()),
            exec(second),
            exec(first),
            exec(json!({"op":"call","name":"device_grants","args":{"device":"d1"}})),
        ],
    );
    block_on(harness.send("test"));
    let texts = results(&events.borrow(), "execute");
    assert_eq!(texts.len(), 4);
    assert!(texts[2].starts_with("Non exécuté"), "{}", texts[2]);
    assert!(texts[3].contains("grants"), "{}", texts[3]);
    assert_eq!(host.seen.borrow().len(), 1);
    let runs = journal.runs.borrow();
    let stop = format!("{:?}", runs[0].stop);
    assert!(
        !stop.contains("Refused") && !stop.contains("Budget"),
        "{stop}"
    );
}

fn no_array_without_items(schema: &Value, path: &str) {
    if let Some(object) = schema.as_object() {
        if object.get("type") == Some(&json!("array")) {
            assert!(
                object.contains_key("items"),
                "{path} is an array without items"
            );
        }
        for (key, value) in object {
            no_array_without_items(value, &format!("{path}/{key}"));
        }
    } else if let Some(list) = schema.as_array() {
        for (i, value) in list.iter().enumerate() {
            no_array_without_items(value, &format!("{path}/{i}"));
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn every_array_in_the_execute_schema_declares_its_items() {
    // OpenAI-compatible providers and Gemini reject an array schema without `items`.
    let (_, tb) = devices(0);
    let spec = tb
        .specs()
        .into_iter()
        .find(|s| s.name == "execute")
        .unwrap();
    no_array_without_items(&spec.parameters, "");
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn a_request_that_only_wanted_to_read_is_never_told_to_act() {
    for sent in [
        json!({"op":"describe","tool":"device_grants"}),
        json!({"op":"help","name":"device_grants"}),
        json!({"op":"search","name":"device_grants"}),
        json!({"op":"describe","call":"device_grants"}),
    ] {
        let (host, tb) = devices(0);
        let out = block_on(tb.call(&exec(sent.clone())));
        assert!(out.invalid_arguments, "{sent}");
        let quoted: Value =
            serde_json::from_str(out.text.split_once("Send exactly: execute ").unwrap().1).unwrap();
        assert_ne!(quoted["op"], "call", "{sent}: {}", out.text);
        assert!(host.seen.borrow().is_empty(), "{sent}");
    }
}

/// Mesuré dans l'Atelier (décembre 2026) : son rendu scellait la cause et
/// effaçait le marqueur — 8 appels identiques exécutés au lieu de 3. Le garde
/// ne doit dépendre d'aucun hôte : le marqueur est posé APRÈS le rendu.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn a_host_renderer_that_rewrites_the_cause_does_not_disarm_the_guard() {
    let host = Rc::new(Devices::default());
    host.failures.set(u32::MAX);
    let tb = Rc::new(
        ExecToolbox::new(host.clone(), vec![], Budget::default())
            .unwrap()
            .with_result_renderer(Rc::new(|mut outcome| {
                for cause in [&mut outcome.refused, &mut outcome.failed]
                    .into_iter()
                    .flatten()
                {
                    *cause = "sealed by the host".into();
                }
                outcome
            })),
    );
    let same = exec(json!({"op":"call","name":"device_grants","args":{"device":"d1"}}));
    let (harness, _, _, events) = script_harness(tb, vec![same.clone(); 8]);
    block_on(harness.send("test"));
    assert_eq!(host.seen.borrow().len(), 3);
    let texts = results(&events.borrow(), "execute");
    assert!(texts[3].starts_with("execute_repeated:"), "{}", texts[3]);
    assert!(
        texts[5..]
            .iter()
            .all(|text| text.starts_with("Non exécuté")),
        "a further identical call still ends without host effect"
    );
}

/// Coupure mesurée dans l'Atelier : derrière `execute`, le modèle ne lisait que
/// `tool_failed: … exit 1`, jamais le stderr — il renvoyait donc le même appel.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn what_a_failing_tool_said_reaches_the_model_and_never_the_cause() {
    let (host, tb) = devices(u32::MAX);
    let long = format!(
        "ran: pair d1\n{}\nerror: no route to host",
        "x".repeat(9_000)
    );
    *host.said.borrow_mut() = Some(long);
    let same = exec(json!({"op":"call","name":"device_grants","args":{"device":"d1"}}));
    let (harness, _, _, events) = script_harness(tb, vec![same.clone(); 4]);
    block_on(harness.send("test"));
    let events = events.borrow();
    let texts = results(&events, "execute");
    assert!(texts[0].starts_with("tool_failed: step 0, device_grants: device offline"));
    assert!(texts[0].contains("ran: pair d1"), "the head is kept");
    assert!(
        texts[0].ends_with("error: no route to host"),
        "{}",
        texts[0]
    );
    assert!(
        texts[0].contains("characters omitted"),
        "a long output is bounded"
    );
    assert!(texts[0].chars().count() < 4_400);
    // The cause carries no tool output, and the guard still counts three.
    for event in events.iter() {
        if let Event::ToolResult {
            failure: Some(cause),
            ..
        } = event
        {
            assert!(!cause.contains("no route to host"), "{cause}");
        }
    }
    assert_eq!(host.seen.borrow().len(), 3);
    assert!(texts[3].starts_with("execute_repeated:"), "{}", texts[3]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn rewording_a_failing_call_does_not_reset_the_count() {
    let d1 = json!({"device":"d1"});
    let spellings = [
        json!({"op":"call","name":"device_grants","args":d1}),
        json!({"name":"device_grants","args":d1}),
        json!({"call":"device_grants","args":d1}),
        json!({"tool":"device_grants","args":d1}),
        json!({"op":"call","name":"device_grants","arguments":d1}),
        json!({"steps":[{"call":"device_grants","args":{"lit":d1}}]}),
    ];
    let (host, tb) = devices(u32::MAX);
    let calls: Vec<ToolCall> = spellings
        .iter()
        .cycle()
        .take(18)
        .cloned()
        .map(exec)
        .collect();
    let (harness, _, _, events) = script_harness(tb, calls);
    block_on(harness.send("test"));
    assert_eq!(host.seen.borrow().len(), 3, "reworded repeats still count");
    let texts = results(&events.borrow(), "execute");
    assert!(texts.iter().any(|t| t.starts_with("execute_repeated:")));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn a_success_elsewhere_reopens_the_retry() {
    let (host, tb) = devices(u32::MAX);
    let grants = exec(json!({"op":"call","name":"device_grants","args":{"device":"d1"}}));
    let fix = exec(json!({"op":"call","name":"note-add","args":{}}));
    let mut calls = vec![grants.clone(); 3];
    calls.push(fix);
    calls.push(grants);
    let (harness, _, _, events) = script_harness(tb, calls);
    block_on(harness.send("test"));
    assert_eq!(host.seen.borrow().len(), 4, "the retry after the fix runs");
    let texts = results(&events.borrow(), "execute");
    assert!(texts[4].contains("grants"), "{}", texts[4]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn argument_values_never_reach_the_journal_or_the_error_texts() {
    let secret = "S3CRET-hunter2";
    let (_, tb) = devices(0);
    let composed: Rc<dyn Toolbox> = Rc::new(Toolboxes::new().with(tb.clone()));
    for tb in [tb as Rc<dyn Toolbox>, composed] {
        let (harness, _, journal, events) = script_harness(
            tb,
            vec![
                // malformed forms
                exec(json!({"name":"device_grants","args":{"password":secret},"bogus":1})),
                exec(
                    json!({"op":"search","steps":[{"call":"x","args":{"password":secret}},{"bogus":1}]}),
                ),
                exec(json!({"op":"call","steps":[{"call":"x","take":secret}]})),
                exec(json!({"op":"run","name":"device_grants","args":{"password":secret}})),
                // direct call of a tool that is not direct
                call("device_grants", json!({"password":secret})),
            ],
        );
        block_on(harness.send("test"));
        // What the model sent back (`ToolUse`) is its own input, not our text.
        let events = format!(
            "{:?}",
            events
                .borrow()
                .iter()
                .filter(|e| !matches!(e, Event::ToolUse { .. }))
                .collect::<Vec<_>>()
        );
        let journal = format!("{:?}", journal.runs.borrow());
        assert!(!events.contains(secret), "events: {events}");
        assert!(!journal.contains(secret), "journal: {journal}");
    }
}
