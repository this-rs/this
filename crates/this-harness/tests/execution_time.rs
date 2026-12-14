use async_trait::async_trait;
use futures::executor::block_on;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use this_harness::{
    Cancel, Clock, ContextPlacement, Delta, Failure, Finish, Harness, Limits, Message, Outcome,
    Reply, Request, Sleep, ToolSpec, Toolbox, Transport,
};

const MIDNIGHT: f64 = 1_798_329_600_000.0; // 2026-12-27T00:00:00Z

struct HostClock(Cell<f64>);

impl Clock for HostClock {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }
    fn now_mono_ms(&self) -> f64 {
        42.0
    }
    fn sleep(&self, _: u64) -> Option<Sleep> {
        None
    }
}

#[derive(Default)]
struct Model(RefCell<Vec<Request>>);

#[async_trait(?Send)]
impl Transport for Model {
    async fn stream(&self, request: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        self.0.borrow_mut().push(request.clone());
        Ok(Reply {
            text: "ok".into(),
            finish: Finish::Stop,
            ..Reply::default()
        })
    }
}

struct NoTools;

#[async_trait(?Send)]
impl Toolbox for NoTools {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![]
    }
    async fn call(&self, _: &this_harness::ToolCall) -> Outcome {
        unreachable!()
    }
}

#[test]
fn utc_is_fresh_at_midnight_in_the_wire_tail_and_absent_from_history() {
    block_on(async {
        let clock = Rc::new(HostClock(Cell::new(MIDNIGHT - 1_000.0)));
        let engine = Rc::new(Model::default());
        let harness = Harness::new(
            "stable",
            Limits::default(),
            engine.clone(),
            Rc::new(NoTools),
            |_| {},
        )
        .with_clock(clock.clone())
        .with_context_placement(ContextPlacement::Persisted)
        .with_execution_time();
        harness.send("before midnight").await;
        clock.0.set(MIDNIGHT + 2_000.0);
        harness.send("next day").await;

        let reqs = engine.0.borrow();
        assert_eq!(reqs.len(), 2);
        let before = reqs[0].thread();
        let after = reqs[1].thread();
        let first = Message::system("Heure UTC au début de cette requête : 2026-12-26T23:59:59Z.");
        let now = Message::system("Heure UTC au début de cette requête : 2026-12-27T00:00:02Z.");
        assert_eq!(before.last(), Some(&first));
        assert_eq!(after.last(), Some(&now));
        assert_eq!(&after[..before.len() - 1], &before[..before.len() - 1]);
        assert!(!after.contains(&first));
        assert_eq!(
            reqs[1].thread_without_conversation_memory().last(),
            Some(&now)
        );
        let rendered = reqs[1].openai_messages();
        let suffix = rendered.as_array().unwrap().last().unwrap();
        assert_eq!(suffix["role"], "system");
        assert_eq!(
            suffix["content"],
            "Heure UTC au début de cette requête : 2026-12-27T00:00:02Z."
        );
        assert!(
            !harness
                .transcript()
                .iter()
                .any(|m| matches!(m, Message::System { .. }))
        );
        assert!(!format!("{:?}", harness.snapshot()).contains("Heure UTC"));
    });
}

#[test]
fn opt_out_and_invalid_wall_clock_keep_the_legacy_request() {
    block_on(async {
        for (enabled, clock) in [(false, MIDNIGHT), (true, f64::NAN), (true, f64::MAX)] {
            let engine = Rc::new(Model::default());
            let h = Harness::new(
                "stable",
                Limits::default(),
                engine.clone(),
                Rc::new(NoTools),
                |_| {},
            )
            .with_clock(Rc::new(HostClock(Cell::new(clock))));
            let h = if enabled { h.with_execution_time() } else { h };
            h.send("question").await;
            let thread = engine.0.borrow()[0].thread();
            assert_eq!(
                thread,
                [Message::system("stable"), Message::user("question")]
            );
        }
    });
}

#[test]
fn the_clock_suffix_is_accounted_for_in_the_estimated_budget() {
    block_on(async {
        use this_harness::{Event, estimate_request_tokens};
        let engine = Rc::new(Model::default());
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        let budget = 12;
        let model = Harness::new(
            "stable",
            Limits {
                context_budget: Some(budget),
                ..Limits::default()
            },
            engine.clone(),
            Rc::new(NoTools),
            move |event| sink.borrow_mut().push(event),
        )
        .with_clock(Rc::new(HostClock(Cell::new(MIDNIGHT))))
        .with_execution_time();
        model.send("question").await;
        let sent = estimate_request_tokens(&engine.0.borrow()[0]);
        assert!(sent > budget);
        assert!(events.borrow().iter().any(|e| matches!(e, Event::Trimmed {
            over_budget: true, excess, ..
        } if *excess == sent - budget)));
    });
}
