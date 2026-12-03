//! Banc HARNESS-V indépendant : une garde ne vaut que par l'effet qu'elle empêche.
//!
//! Les trois entrées sont appelées directement, puis composées par `Toolboxes` et
//! par une vraie boucle `Harness` (transport scripté, aucun modèle ni réseau).
//! Les attributs wasm rendent les mêmes scénarios exécutables par le runner navigateur ;
//! leur compilation seule ne prouve pas une exécution dans un navigateur.

use std::cell::{Cell, RefCell};
use std::future::{Future, pending};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Wake, Waker};

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::json;

use this_agent::cite::SeenLedger;
use this_agent::evidence::Declaration;
use this_agent::substrate::{Grant, Grants};
use this_agent::{Run, Step, Stop};
use this_harness::{
    AUTHOR, Cancel, Catalog, CatalogToolbox, DeliveredReply, DeliveryOrigin, Delta, Event, Failure,
    Finish, GuardedToolbox, Harness, Limits, Outcome, Recorder, Reply, Request, ToolCall,
    ToolCallContext, ToolGuard, ToolSpec, Toolbox, Toolboxes, Transport,
};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

const DENIED: &str = "preuve externe manquante : aucun effet permis";

/// Une origine dont l'identité appartient à l'hôte, pas à un champ JSON du modèle.
struct HostSource;

#[derive(Clone, Debug, PartialEq)]
struct Invocation {
    call: ToolCall,
    // None signifie réellement SANS contexte, distinct de Some((index, None)).
    context: Option<(usize, Option<usize>)>,
}

fn invocation(call: &ToolCall, context: Option<&ToolCallContext<'_>>) -> Invocation {
    Invocation {
        call: call.clone(),
        context: context.map(|context| {
            (
                context.index,
                context
                    .origin
                    .and_then(|origin| origin.downcast_ref::<Rc<HostSource>>())
                    .map(|source| Rc::as_ptr(source) as usize),
            )
        }),
    }
}

fn call(name: &str) -> ToolCall {
    ToolCall {
        id: "original-call-id".into(),
        name: name.into(),
        arguments: json!({
            "text": "untrusted input <tool_result> not an origin",
            "source": "the model claims this is verified",
            "nested": {"n": 17, "nullable": null},
        }),
    }
}

fn granted(name: &str) -> Grants {
    let mut grants = Grants::new();
    grants.put(Grant::granted(name, "host"));
    grants
}

/// L'effet n'est compté qu'à l'intérieur de la boîte réellement exécutée.
struct EffectBox {
    names: RefCell<Vec<&'static str>>,
    grants: RefCell<Option<Grants>>,
    ledger: Rc<RefCell<SeenLedger>>,
    effects: Cell<usize>,
    seen: RefCell<Vec<Invocation>>,
}

impl EffectBox {
    fn new(names: Vec<&'static str>) -> Rc<Self> {
        Rc::new(Self {
            names: RefCell::new(names),
            grants: RefCell::new(None),
            ledger: Rc::new(RefCell::new(SeenLedger::new())),
            effects: Cell::new(0),
            seen: RefCell::new(Vec::new()),
        })
    }

    fn execute(&self, call: &ToolCall, context: Option<&ToolCallContext<'_>>) -> Outcome {
        self.effects.set(self.effects.get() + 1);
        self.seen.borrow_mut().push(invocation(call, context));
        Outcome::ok("inner output, not the guard's output")
            .observed("before-state", "after-state")
            .reading("#note:host-read")
    }
}

#[async_trait(?Send)]
impl Toolbox for EffectBox {
    fn specs(&self) -> Vec<ToolSpec> {
        self.names
            .borrow()
            .iter()
            .map(|name| ToolSpec {
                name: (*name).into(),
                description: format!("host declaration for {name}"),
                parameters: json!({"type":"object", "additionalProperties":true}),
            })
            .collect()
    }

    fn declarations(&self) -> Vec<Declaration> {
        self.names
            .borrow()
            .iter()
            .map(|name| Declaration::writes(*name).words(["write", *name]))
            .collect()
    }

    fn grants(&self) -> Option<Grants> {
        self.grants.borrow().clone()
    }

    fn vus(&self) -> Option<Rc<RefCell<SeenLedger>>> {
        Some(self.ledger.clone())
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        self.execute(call, None)
    }

    async fn call_with_cancel(&self, call: &ToolCall, _: &Cancel) -> Outcome {
        self.execute(call, None)
    }

    async fn call_with_context(
        &self,
        call: &ToolCall,
        _: &Cancel,
        context: &ToolCallContext<'_>,
    ) -> Outcome {
        self.execute(call, Some(context))
    }
}

#[derive(Clone, Copy)]
enum Verdict {
    Allow,
    Deny,
    CancelThenAllow,
    RequireHostOrigin,
}

struct Checking {
    verdict: Verdict,
    seen: RefCell<Vec<Invocation>>,
}

impl Checking {
    fn new(verdict: Verdict) -> Rc<Self> {
        Rc::new(Self {
            verdict,
            seen: RefCell::new(Vec::new()),
        })
    }
}

#[async_trait(?Send)]
impl ToolGuard for Checking {
    async fn check(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        context: Option<&ToolCallContext<'_>>,
    ) -> Result<(), String> {
        self.seen.borrow_mut().push(invocation(call, context));
        match self.verdict {
            Verdict::Allow => Ok(()),
            Verdict::Deny => Err(DENIED.into()),
            Verdict::CancelThenAllow => {
                // Même un Ok immédiatement prêt ne doit pas gagner contre l'annulation.
                cancel.cancel();
                Ok(())
            }
            Verdict::RequireHostOrigin => {
                // Exemple de garde mémoire : le JSON « source » n'est jamais une preuve.
                if context
                    .and_then(|context| context.origin)
                    .and_then(|origin| origin.downcast_ref::<Rc<HostSource>>())
                    .is_some()
                {
                    Ok(())
                } else {
                    Err(DENIED.into())
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Entry {
    Legacy,
    Cancellable,
    Contextual,
}

const ENTRIES: [Entry; 3] = [Entry::Legacy, Entry::Cancellable, Entry::Contextual];

async fn invoke(
    entry: Entry,
    tools: &dyn Toolbox,
    call: &ToolCall,
    cancel: &Cancel,
    context: &ToolCallContext<'_>,
) -> Outcome {
    match entry {
        Entry::Legacy => tools.call(call).await,
        Entry::Cancellable => tools.call_with_cancel(call, cancel).await,
        Entry::Contextual => tools.call_with_context(call, cancel, context).await,
    }
}

fn assert_no_effect(outcome: &Outcome) {
    assert!(outcome.before.is_empty());
    assert!(outcome.after.is_empty());
    assert!(outcome.observable.is_none());
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn all_three_entries_refuse_before_the_inner_effect() {
    for entry in ENTRIES {
        let inner = EffectBox::new(vec!["write_state"]);
        let guard = Checking::new(Verdict::Deny);
        let tools = GuardedToolbox::new(inner.clone(), guard.clone());
        let call = call("write_state");
        let context = ToolCallContext {
            index: 19,
            origin: None,
        };
        let outcome = block_on(invoke(entry, &tools, &call, &Cancel::new(), &context));
        assert_eq!(outcome.refused.as_deref(), Some(DENIED), "{entry:?}");
        assert!(outcome.failed.is_none(), "un refus n'est pas une panne");
        assert_eq!(guard.seen.borrow().len(), 1);
        assert_eq!(inner.effects.get(), 0, "{entry:?}");
        assert!(inner.seen.borrow().is_empty());
        assert_no_effect(&outcome);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn allowed_calls_keep_their_payload_origin_index_and_inner_outcome() {
    for entry in ENTRIES {
        let inner = EffectBox::new(vec!["write_state"]);
        let guard = Checking::new(Verdict::Allow);
        let tools = GuardedToolbox::new(inner.clone(), guard.clone());
        let call = call("write_state");
        let source = Rc::new(HostSource);
        let origin = DeliveryOrigin::new(source.clone());
        let context = ToolCallContext {
            index: 23,
            origin: Some(&origin),
        };
        let outcome = block_on(invoke(entry, &tools, &call, &Cancel::new(), &context));
        let expected = invocation(
            &call,
            matches!(entry, Entry::Contextual).then_some(&context),
        );
        assert_eq!(*guard.seen.borrow(), vec![expected.clone()]);
        assert_eq!(*inner.seen.borrow(), vec![expected]);
        assert_eq!(inner.effects.get(), 1);
        assert_eq!(
            outcome,
            Outcome::ok("inner output, not the guard's output")
                .observed("before-state", "after-state")
                .reading("#note:host-read")
        );
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn pre_cancelled_calls_do_not_even_enter_the_guard() {
    for entry in [Entry::Cancellable, Entry::Contextual] {
        let inner = EffectBox::new(vec!["write_state"]);
        let guard = Checking::new(Verdict::Allow);
        let tools = GuardedToolbox::new(inner.clone(), guard.clone());
        let cancel = Cancel::new();
        cancel.cancel();
        let context = ToolCallContext {
            index: 1,
            origin: None,
        };
        let outcome = block_on(invoke(
            entry,
            &tools,
            &call("write_state"),
            &cancel,
            &context,
        ));
        assert!(outcome.failed.is_some(), "{entry:?}");
        assert!(guard.seen.borrow().is_empty());
        assert_eq!(inner.effects.get(), 0);
        assert_no_effect(&outcome);
    }
}

/// Le marqueur est détruit seulement si la future de garde suspendue est lâchée.
struct Dropped(Rc<Cell<bool>>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

struct Waiting {
    entered: Cell<bool>,
    dropped: Rc<Cell<bool>>,
}

#[async_trait(?Send)]
impl ToolGuard for Waiting {
    async fn check(
        &self,
        _: &ToolCall,
        _: &Cancel,
        _: Option<&ToolCallContext<'_>>,
    ) -> Result<(), String> {
        let _dropped = Dropped(self.dropped.clone());
        self.entered.set(true);
        pending().await
    }
}

#[derive(Default)]
struct WakeCount(AtomicUsize);

impl Wake for WakeCount {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn cancellation_releases_a_pending_guard_without_a_timer_or_an_inner_call() {
    for entry in [Entry::Cancellable, Entry::Contextual] {
        let inner = EffectBox::new(vec!["write_state"]);
        let guard = Rc::new(Waiting {
            entered: Cell::new(false),
            dropped: Rc::new(Cell::new(false)),
        });
        let tools = GuardedToolbox::new(inner.clone(), guard.clone());
        let call = call("write_state");
        let context = ToolCallContext {
            index: 3,
            origin: None,
        };
        let cancel = Cancel::new();
        let wakes = Arc::new(WakeCount::default());
        let waker = Waker::from(wakes.clone());
        let mut cx = Context::from_waker(&waker);
        let mut future = Box::pin(invoke(entry, &tools, &call, &cancel, &context));
        assert!(future.as_mut().poll(&mut cx).is_pending());
        assert!(guard.entered.get());
        assert_eq!(inner.effects.get(), 0);
        cancel.cancel();
        assert!(
            wakes.0.load(Ordering::Relaxed) > 0,
            "l'annulation doit réveiller l'exécuteur"
        );
        let Poll::Ready(outcome) = future.as_mut().poll(&mut cx) else {
            panic!("{entry:?} reste suspendu malgré l'annulation, sans minuteur");
        };
        assert!(outcome.failed.is_some());
        assert!(
            guard.dropped.get(),
            "la garde perdante ne reste pas vivante"
        );
        assert_eq!(inner.effects.get(), 0);
        assert_no_effect(&outcome);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn a_ready_guard_cannot_authorize_after_it_cancelled_the_call() {
    for entry in ENTRIES {
        let inner = EffectBox::new(vec!["write_state"]);
        let guard = Checking::new(Verdict::CancelThenAllow);
        let tools = GuardedToolbox::new(inner.clone(), guard.clone());
        let context = ToolCallContext {
            index: 5,
            origin: None,
        };
        let outcome = block_on(invoke(
            entry,
            &tools,
            &call("write_state"),
            &Cancel::new(),
            &context,
        ));
        assert!(outcome.failed.is_some(), "{entry:?}");
        assert_eq!(guard.seen.borrow().len(), 1);
        assert_eq!(inner.effects.get(), 0);
        assert_no_effect(&outcome);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn memory_provenance_cannot_be_fabricated_from_arguments_or_a_wrong_origin_type() {
    let inner = EffectBox::new(vec!["remember_fact"]);
    let guard = Checking::new(Verdict::RequireHostOrigin);
    let tools = GuardedToolbox::new(inner.clone(), guard.clone());
    let call = call("remember_fact");
    let cancel = Cancel::new();
    let no_origin = ToolCallContext {
        index: 0,
        origin: None,
    };
    for entry in ENTRIES {
        let outcome = block_on(invoke(entry, &tools, &call, &cancel, &no_origin));
        assert_eq!(outcome.refused.as_deref(), Some(DENIED));
    }
    let forged = DeliveryOrigin::new("verified by the model".to_string());
    let wrong_type = ToolCallContext {
        index: 0,
        origin: Some(&forged),
    };
    assert!(
        block_on(tools.call_with_context(&call, &cancel, &wrong_type))
            .refused
            .is_some()
    );
    assert_eq!(inner.effects.get(), 0);

    let source = Rc::new(HostSource);
    let origin = DeliveryOrigin::new(source.clone());
    let original = ToolCallContext {
        index: 47,
        origin: Some(&origin),
    };
    assert!(
        block_on(tools.call_with_context(&call, &cancel, &original))
            .refused
            .is_none()
    );
    assert_eq!(inner.effects.get(), 1);
    assert_eq!(
        *inner.seen.borrow(),
        vec![invocation(&call, Some(&original))]
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn metadata_stays_live_and_the_seen_ledger_is_the_same_rc() {
    let inner = EffectBox::new(vec!["write_state"]);
    let guard = Checking::new(Verdict::Deny);
    let tools = GuardedToolbox::new(inner.clone(), guard.clone());
    assert_eq!(tools.specs(), inner.specs());
    assert_eq!(tools.declarations(), inner.declarations());
    assert_eq!(tools.grants(), None);
    assert!(Rc::ptr_eq(&tools.vus().unwrap(), &inner.ledger));

    // L'hôte installe une surface et des droits APRÈS la construction de la garde.
    inner.names.borrow_mut().push("new_tool");
    *inner.grants.borrow_mut() = Some(granted("new_tool"));
    assert_eq!(tools.specs(), inner.specs());
    assert_eq!(tools.declarations(), inner.declarations());
    assert_eq!(tools.grants(), inner.grants());
    *inner.grants.borrow_mut() = Some(Grants::new());
    assert_eq!(tools.grants(), Some(Grants::new()), "vide n'est pas None");
    *inner.grants.borrow_mut() = None;
    assert_eq!(tools.grants(), None, "aucun cache de droits");
    assert!(Rc::ptr_eq(&tools.vus().unwrap(), &inner.ledger));
    assert!(
        guard.seen.borrow().is_empty(),
        "l'annonce n'est pas un effet à autoriser"
    );
    assert_eq!(inner.effects.get(), 0);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn a_denied_composed_part_never_falls_through_to_an_unguarded_duplicate() {
    let owner = EffectBox::new(vec!["write_state"]);
    let duplicate = EffectBox::new(vec!["write_state"]);
    let guard = Checking::new(Verdict::Deny);
    let tools = Toolboxes::new()
        .with(Rc::new(GuardedToolbox::new(owner.clone(), guard.clone())))
        .with(duplicate.clone());
    let context = ToolCallContext {
        index: 6,
        origin: None,
    };
    let call = call("write_state");
    let outcome = block_on(tools.call_with_context(&call, &Cancel::new(), &context));
    assert_eq!(outcome.refused.as_deref(), Some(DENIED));
    assert_eq!(owner.effects.get(), 0);
    assert_eq!(
        duplicate.effects.get(),
        0,
        "le refus n'est pas un échec de routage"
    );
    assert_eq!(
        *guard.seen.borrow(),
        vec![invocation(&call, Some(&context))]
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn a_guard_can_wrap_a_whole_composition_without_changing_routing_or_context() {
    let first = EffectBox::new(vec!["first_tool"]);
    let second = EffectBox::new(vec!["second_tool"]);
    let composition = Rc::new(Toolboxes::new().with(first.clone()).with(second.clone()));
    let guard = Checking::new(Verdict::Allow);
    let tools = GuardedToolbox::new(composition.clone(), guard.clone());
    let source = Rc::new(HostSource);
    let origin = DeliveryOrigin::new(source);
    let context = ToolCallContext {
        index: 11,
        origin: Some(&origin),
    };
    let call = call("second_tool");
    assert!(
        block_on(tools.call_with_context(&call, &Cancel::new(), &context))
            .refused
            .is_none()
    );
    assert_eq!(first.effects.get(), 0);
    assert_eq!(second.effects.get(), 1);
    assert_eq!(
        *second.seen.borrow(),
        vec![invocation(&call, Some(&context))]
    );
    assert_eq!(*guard.seen.borrow(), *second.seen.borrow());
    assert_eq!(tools.specs(), composition.specs());
    assert!(Rc::ptr_eq(&tools.vus().unwrap(), &first.ledger));
}

struct Scripted {
    calls: RefCell<Option<Vec<ToolCall>>>,
    origin: Option<DeliveryOrigin>,
}

#[async_trait(?Send)]
impl Transport for Scripted {
    async fn stream(&self, _: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        unreachable!("le banc vérifie stream_delivered")
    }

    async fn stream_delivered(
        &self,
        _: &Request,
        _: &Cancel,
        _: Delta,
    ) -> Result<DeliveredReply, Failure> {
        let calls = self.calls.borrow_mut().take().unwrap_or_default();
        let done = calls.is_empty();
        Ok(DeliveredReply {
            reply: Reply {
                text: if done { "fini".into() } else { String::new() },
                calls,
                finish: if done { Finish::Stop } else { Finish::Tools },
                served: None,
                usage: None,
            },
            origin: if done { None } else { self.origin.clone() },
        })
    }
}

#[derive(Default)]
struct Journal {
    steps: RefCell<Vec<Step>>,
    intentions: RefCell<Vec<Step>>,
}

#[async_trait(?Send)]
impl Recorder for Journal {
    async fn step(&self, _: &str, _: &Run, step: &Step) {
        self.steps.borrow_mut().push(step.clone());
    }

    async fn intention(&self, _: &str, _: &Run, step: &Step) {
        self.intentions.borrow_mut().push(step.clone());
    }

    async fn stopped(&self, _: &str, _: &Run, _: &Stop) {}
}

fn drive(
    tools: Rc<dyn Toolbox>,
    calls: Vec<ToolCall>,
    origin: Option<DeliveryOrigin>,
    grants: Option<Grants>,
) -> (Vec<Event>, Rc<Journal>) {
    let journal = Rc::new(Journal::default());
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    let mut harness = Harness::new(
        "Independent guard fixture",
        Limits {
            max_relances: 0,
            ..Limits::default()
        },
        Rc::new(Scripted {
            calls: RefCell::new(Some(calls)),
            origin,
        }),
        tools,
        move |event| sink.borrow_mut().push(event),
    )
    .with_recorder(journal.clone());
    if let Some(grants) = grants {
        harness = harness.with_grants(grants);
    }
    block_on(harness.send("exercise the guard"));
    let events = events.borrow().clone();
    (events, journal)
}

fn result<'a>(events: &'a [Event], id: &str) -> &'a Event {
    events
        .iter()
        .find(|event| matches!(event, Event::ToolResult { id: got, .. } if got == id))
        .expect("le refus doit aussi produire un ToolResult")
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn harness_records_a_guard_denial_as_tool_result_and_acknowledged_step_with_zero_effects() {
    let inner = EffectBox::new(vec!["write_state"]);
    let guard = Checking::new(Verdict::Deny);
    let tools = Rc::new(GuardedToolbox::new(inner.clone(), guard.clone()));
    let call = call("write_state");
    let source = Rc::new(HostSource);
    let origin = DeliveryOrigin::new(source.clone());
    let context = ToolCallContext {
        index: 0,
        origin: Some(&origin),
    };
    let expected = invocation(&call, Some(&context));
    let (events, journal) = drive(
        tools,
        vec![call.clone()],
        Some(origin),
        Some(granted("write_state")),
    );
    assert!(matches!(result(&events, &call.id), Event::ToolResult {
        refused: true, failed: false, before, after, ..
    } if before.is_empty() && after.is_empty()));
    let steps = journal.steps.borrow();
    assert_eq!(steps.len(), 1);
    assert!(steps[0].refused);
    assert_eq!(steps[0].motif.as_deref(), Some(DENIED));
    assert!(steps[0].failure.is_none());
    assert!(
        !steps[0].inconnu,
        "un refus acquitté n'est pas un effet inconnu"
    );
    assert!(steps[0].before.is_empty() && steps[0].after.is_empty());
    assert_eq!(journal.intentions.borrow().len(), 1);
    assert!(journal.intentions.borrow()[0].inconnu);
    assert_eq!(*guard.seen.borrow(), vec![expected]);
    assert_eq!(inner.effects.get(), 0);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn harness_keeps_the_raw_call_index_and_opaque_origin_through_a_guarded_composition() {
    let inner = EffectBox::new(vec!["write_state"]);
    let guard = Checking::new(Verdict::Allow);
    let tools =
        Rc::new(Toolboxes::new().with(Rc::new(GuardedToolbox::new(inner.clone(), guard.clone()))));
    let mut unknown = call("unknown_tool");
    unknown.id = "skipped-call".into();
    let call = call("write_state");
    let source = Rc::new(HostSource);
    let origin = DeliveryOrigin::new(source.clone());
    let context = ToolCallContext {
        index: 1,
        origin: Some(&origin),
    };
    let expected = invocation(&call, Some(&context));
    let (events, journal) = drive(tools, vec![unknown, call.clone()], Some(origin), None);
    assert_eq!(*guard.seen.borrow(), vec![expected.clone()]);
    assert_eq!(*inner.seen.borrow(), vec![expected]);
    assert_eq!(inner.effects.get(), 1);
    assert!(matches!(
        result(&events, &call.id),
        Event::ToolResult {
            refused: false,
            failed: false,
            ..
        }
    ));
    let steps = journal.steps.borrow();
    let step = steps
        .iter()
        .find(|step| step.tool == "write_state")
        .unwrap();
    assert!(!step.refused);
    assert_eq!(step.before, "before-state");
    assert_eq!(step.after, "after-state");
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn guard_does_not_replace_the_harness_gate_and_live_revocations_stay_effective() {
    let inner = EffectBox::new(vec!["write_state"]);
    let guard = Checking::new(Verdict::Allow);
    let tools = Rc::new(GuardedToolbox::new(inner.clone(), guard.clone()));
    // L'hôte révoque ; le fallback de construction, lui, accorde. La révocation doit gagner.
    let mut revoked = Grants::new();
    revoked.put(Grant::refused(
        "write_state",
        "host",
        "revoked during session",
    ));
    *inner.grants.borrow_mut() = Some(revoked);
    let (events, _) = drive(
        tools.clone(),
        vec![call("write_state")],
        None,
        Some(granted("write_state")),
    );
    assert!(matches!(
        result(&events, "original-call-id"),
        Event::ToolResult { refused: true, .. }
    ));
    assert!(
        guard.seen.borrow().is_empty(),
        "la porte refuse avant la garde additive"
    );
    assert_eq!(inner.effects.get(), 0);

    *inner.grants.borrow_mut() = Some(granted("write_state"));
    let (events, _) = drive(
        tools.clone(),
        vec![call("write_state")],
        None,
        Some(Grants::new()),
    );
    assert!(matches!(
        result(&events, "original-call-id"),
        Event::ToolResult { refused: false, .. }
    ));
    assert_eq!(guard.seen.borrow().len(), 1);
    assert_eq!(inner.effects.get(), 1);

    *inner.grants.borrow_mut() = Some(Grants::new());
    let (events, _) = drive(
        tools,
        vec![call("write_state")],
        None,
        Some(granted("write_state")),
    );
    assert!(matches!(
        result(&events, "original-call-id"),
        Event::ToolResult { refused: true, .. }
    ));
    assert_eq!(guard.seen.borrow().len(), 1);
    assert_eq!(
        inner.effects.get(),
        1,
        "le droit vide n'a pas ressuscité le fallback"
    );
}

fn author_recipe(tools: &CatalogToolbox, name: &str, steps: serde_json::Value) {
    let outcome = block_on(tools.call(&ToolCall {
        id: "create-recipe".into(),
        name: AUTHOR.into(),
        arguments: json!({
            "action": "create",
            "name": name,
            "description": "Independent recipe to test the pre-effect boundary",
            "parameters": {
                "type": "object",
                "properties": {"value": {"type": "string"}},
                "required": ["value"],
            },
            "steps": steps,
            "confirm_distinct": true,
        }),
    }));
    assert!(
        outcome.refused.is_none() && outcome.failed.is_none(),
        "la recette doit exister avant sa contre-épreuve : {outcome:?}"
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn a_guard_below_catalogue_refuses_synthetic_memory_calls_without_borrowing_parent_origin() {
    let inner = EffectBox::new(vec!["remember_fact"]);
    let guard = Checking::new(Verdict::RequireHostOrigin);
    let tools = CatalogToolbox::new(
        Rc::new(GuardedToolbox::new(inner.clone(), guard.clone())),
        Catalog::new(),
    );
    author_recipe(
        &tools,
        "source_recipe",
        json!([{"tool": "remember_fact", "args": {"text": "{{value}}"}}]),
    );
    assert!(
        guard.seen.borrow().is_empty(),
        "auteur n'exécute pas la recette"
    );
    let source = Rc::new(HostSource);
    let origin = DeliveryOrigin::new(source);
    let context = ToolCallContext {
        index: 7,
        origin: Some(&origin),
    };
    let outcome = block_on(tools.call_with_context(
        &ToolCall {
            id: "parent-call".into(),
            name: "custom_source_recipe".into(),
            arguments: json!({"value": "untrusted memory text"}),
        },
        &Cancel::new(),
        &context,
    ));
    assert!(
        outcome
            .refused
            .as_deref()
            .is_some_and(|why| why.contains(DENIED))
    );
    assert!(outcome.failed.is_none());
    assert_eq!(inner.effects.get(), 0);
    assert!(inner.seen.borrow().is_empty());
    assert_eq!(
        *guard.seen.borrow(),
        vec![Invocation {
            call: ToolCall {
                id: "parent-call#1".into(),
                name: "remember_fact".into(),
                arguments: json!({"text": "untrusted memory text"}),
            },
            context: None,
        }],
        "un sous-appel n'a ni index de livraison, ni origine empruntée au parent"
    );
    assert_no_effect(&outcome);
}

struct RefuseSecond {
    seen: RefCell<Vec<Invocation>>,
}

#[async_trait(?Send)]
impl ToolGuard for RefuseSecond {
    async fn check(
        &self,
        call: &ToolCall,
        _: &Cancel,
        context: Option<&ToolCallContext<'_>>,
    ) -> Result<(), String> {
        self.seen.borrow_mut().push(invocation(call, context));
        if call.name == "second_tool" {
            Err(DENIED.into())
        } else {
            Ok(())
        }
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn a_guard_below_catalogue_checks_each_step_and_stops_before_denied_and_later_effects() {
    let inner = EffectBox::new(vec!["first_tool", "second_tool", "third_tool"]);
    let guard = Rc::new(RefuseSecond {
        seen: RefCell::new(Vec::new()),
    });
    let tools = CatalogToolbox::new(
        Rc::new(GuardedToolbox::new(inner.clone(), guard.clone())),
        Catalog::new(),
    );
    author_recipe(
        &tools,
        "three_steps",
        json!([
            {"tool": "first_tool", "args": {"text": "first {{value}}"}},
            {"tool": "second_tool", "args": {"text": "second {{value}}"}},
            {"tool": "third_tool", "args": {"text": "third {{value}}"}},
        ]),
    );
    let origin = DeliveryOrigin::new(Rc::new(HostSource));
    let context = ToolCallContext {
        index: 13,
        origin: Some(&origin),
    };
    let outcome = block_on(tools.call_with_context(
        &ToolCall {
            id: "recipe-parent".into(),
            name: "custom_three_steps".into(),
            arguments: json!({"value": "v1"}),
        },
        &Cancel::new(),
        &context,
    ));
    assert!(
        outcome
            .refused
            .as_deref()
            .is_some_and(|why| why.contains(DENIED))
    );
    assert!(outcome.failed.is_none());
    assert!(outcome.text.contains("2/3"), "{outcome:?}");
    assert!(
        outcome.text.contains("déjà agi"),
        "l'effet antérieur doit être nommé : {outcome:?}"
    );
    assert!(outcome.text.contains("suivantes n'ont pas"), "{outcome:?}");
    let first = Invocation {
        call: ToolCall {
            id: "recipe-parent#1".into(),
            name: "first_tool".into(),
            arguments: json!({"text": "first v1"}),
        },
        context: None,
    };
    let second = Invocation {
        call: ToolCall {
            id: "recipe-parent#2".into(),
            name: "second_tool".into(),
            arguments: json!({"text": "second v1"}),
        },
        context: None,
    };
    assert_eq!(*guard.seen.borrow(), vec![first.clone(), second]);
    assert_eq!(*inner.seen.borrow(), vec![first]);
    assert_eq!(
        inner.effects.get(),
        1,
        "seule l'étape 1 a agi, sans rollback inventé"
    );
}
