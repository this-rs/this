//! Opt-in tail placement preserves the stable thread, never the obsolete
//! ephemeral suffix. No tokenizer, live template or latency claim is made here.
use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use this_agent::substrate::{Grant, Grants};
use this_harness::{
    Cancel, ContextPlacement, ConversationIdentity, ConversationMemory, ConversationMessage,
    ConversationMessageSource, Declaration, Delta, Event, Failure, Finish, Harness, Limits,
    MemoryAssertion, MemoryExchange, MemoryQuery, Message, Outcome, Reply, Request, ToolCall,
    ToolSpec, Toolbox, Transport, TurnContext, estimate_request_tokens,
};

#[derive(Default)]
struct Engine {
    requests: RefCell<Vec<Request>>,
    single_turn: Cell<bool>,
}
#[async_trait(?Send)]
impl Transport for Engine {
    async fn stream(&self, request: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        let n = self.requests.borrow().len();
        self.requests.borrow_mut().push(request.clone());
        Ok(if !self.single_turn.get() && n.is_multiple_of(2) {
            Reply {
                finish: Finish::Tools,
                calls: vec![ToolCall {
                    id: format!("r{n}"),
                    name: "read".into(),
                    arguments: json!({}),
                }],
                ..Reply::default()
            }
        } else {
            Reply {
                finish: Finish::Stop,
                text: "[7]".into(),
                ..Reply::default()
            }
        })
    }
}
#[derive(Default)]
struct Host(Cell<usize>);
#[async_trait(?Send)]
impl Toolbox for Host {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "read".into(),
            description: "read synthetic record".into(),
            parameters: json!({"type":"object"}),
            parallel_safe: false,
        }]
    }
    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::reads("read")]
    }
    async fn call(&self, _: &ToolCall) -> Outcome {
        self.0.set(self.0.get() + 1);
        Outcome::ok("record")
    }
}
#[derive(Default)]
struct Hook(Cell<usize>);
#[async_trait(?Send)]
impl TurnContext for Hook {
    async fn before_turn(&self, _: &[Message]) -> Option<String> {
        self.0.set(self.0.get() + 1);
        Some(format!("EPHEMERAL_HOOK_{}", self.0.get()))
    }
}
fn identity() -> ConversationIdentity {
    ConversationIdentity {
        entity: "entity".into(),
        scope: "allowed".into(),
        conversation: "target".into(),
        session: "session".into(),
    }
}
#[derive(Default)]
struct Memory(RefCell<Vec<MemoryExchange>>);
#[async_trait(?Send)]
impl ConversationMemory for Memory {
    async fn observe(&self, e: &MemoryExchange) -> Result<(), String> {
        self.0.borrow_mut().push(e.clone());
        Ok(())
    }
    async fn recall(&self, _: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String> {
        Ok(vec![])
    }
    async fn recall_assertions(&self, _: &MemoryQuery<'_>) -> Result<Vec<MemoryAssertion>, String> {
        let allowed = MemoryAssertion {
            kind: "preference".into(),
            subject: "project".into(),
            key: "fixture".into(),
            version: "v1".into(),
            text: "ALLOWED_MEMORY".into(),
            identity: identity(),
            source: ConversationMessageSource {
                id: "source".into(),
                author: "fixture".into(),
            },
        };
        let mut private = allowed.clone();
        private.identity.scope = "private".into();
        private.text = "FOREIGN_PRIVATE_MEMORY".into();
        Ok(vec![allowed, private])
    }
}
type Fixture = (
    Harness,
    Rc<Engine>,
    Rc<Host>,
    Rc<Memory>,
    Rc<RefCell<Vec<Event>>>,
);
fn harness(placement: ContextPlacement, budget: Option<usize>) -> Fixture {
    let engine = Rc::new(Engine::default());
    let host = Rc::new(Host::default());
    let memory = Rc::new(Memory::default());
    let events = Rc::new(RefCell::new(vec![]));
    let sink = events.clone();
    let h = Harness::new(
        "STABLE_ENTITY_IDENTITY",
        Limits {
            max_tours: 4,
            context_budget: budget,
            ..Limits::default()
        },
        engine.clone(),
        host.clone(),
        move |e| sink.borrow_mut().push(e),
    )
    .with_turn_context(Rc::new(Hook::default()))
    .with_conversation_memory(identity(), memory.clone())
    .with_context_placement(placement);
    (h, engine, host, memory, events)
}

#[test]
fn tail_keeps_exact_old_transcript_plus_new_messages_and_never_persists_contexts() {
    block_on(async {
        let (h, engine, host, memory, _) = harness(ContextPlacement::Tail, None);
        h.send("first large question ".repeat(512)).await;
        let old = h.transcript();
        h.send("new question").await;
        let requests = engine.requests.borrow();
        assert_eq!(requests.len(), 4);
        assert_eq!(host.0.get(), 2);
        for (i, r) in requests.iter().enumerate() {
            assert_eq!(r.context_placement(), ContextPlacement::Tail);
            let thread = r.thread();
            assert_eq!(thread[0], Message::system("STABLE_ENTITY_IDENTITY"));
            assert_eq!(
                thread[thread.len() - 2],
                Message::system(format!("EPHEMERAL_HOOK_{}", i + 1))
            );
            let recalled = r.conversation_memory_context().expect("memory retained");
            assert_eq!(thread.last().unwrap(), &Message::system(recalled));
            assert!(
                recalled.contains("ALLOWED_MEMORY") && !recalled.contains("FOREIGN_PRIVATE_MEMORY")
            );
            let without = r.thread_without_conversation_memory();
            assert_eq!(without, &thread[..thread.len() - 1]);
            assert!(Message::check_thread(&thread).is_ok());
            assert!(r.model().is_none() && r.provider().is_none());
        }
        let next = requests[2].thread();
        assert_eq!(&next[1..old.len() + 1], old.as_slice());
        assert_eq!(next[old.len() + 1], Message::user("new question"));
        let first = requests[0].thread();
        let second = requests[1].thread();
        let stable_len = first.len() - 2;
        assert_eq!(&second[..stable_len], &first[..stable_len]);
        assert!(matches!(second[stable_len], Message::Assistant { .. }));
        assert!(matches!(second[stable_len + 1], Message::Tool { .. }));
        let saved = serde_json::to_string(&h.snapshot()).unwrap();
        assert!(
            !saved.contains("EPHEMERAL_HOOK")
                && !saved.contains("ALLOWED_MEMORY")
                && !saved.contains("FOREIGN_PRIVATE_MEMORY")
        );
        for e in memory.0.borrow().iter() {
            assert!(!e.user.contains("EPHEMERAL_HOOK") && !e.user.contains("ALLOWED_MEMORY"));
            assert_eq!(e.assistant.as_deref(), Some("[7]"));
        }
    });
}

#[test]
fn tail_reserves_both_contexts_and_tool_schemas_before_fitting_the_history() {
    block_on(async {
        let (h, engine, _, _, events) = harness(ContextPlacement::Tail, Some(2000));
        h.seed(vec![
            Message::user("obsolete history ".repeat(2048)),
            Message::assistant("old reply"),
        ]);
        h.send("current question").await;
        for r in engine.requests.borrow().iter() {
            assert!(estimate_request_tokens(r) <= 2000);
            assert!(r.conversation_memory_context().is_some());
            assert!(r.thread().last().unwrap().text().contains("ALLOWED_MEMORY"));
            assert!(
                !r.thread()
                    .iter()
                    .any(|m| m.text().contains("obsolete history"))
            );
        }
        assert!(
            events
                .borrow()
                .iter()
                .any(|e| matches!(e,Event::Trimmed{messages,..}if *messages>0))
        );
    });
}

#[test]
fn placement_does_not_change_permissions_or_the_host_effect_count() {
    block_on(async {
        for placement in [ContextPlacement::BeforeLastUser, ContextPlacement::Tail] {
            let (h, _, host, _, events) = harness(placement, None);
            let mut grants = Grants::new();
            grants.put(Grant::refused("read", "fixture", "denied"));
            h.with_grants(grants).send("read").await;
            assert_eq!(host.0.get(), 0);
            assert!(
                events
                    .borrow()
                    .iter()
                    .any(|e| matches!(e,Event::ToolResult{tool,refused:true,..}if tool=="read"))
            );
        }
    });
}

#[test]
fn persisted_each_request_extends_the_previous_one_and_shows_memory_once() {
    block_on(async {
        let (h, engine, _, _, _) = harness(ContextPlacement::Persisted, None);
        h.send("first question").await;
        h.send("second question").await;
        let requests = engine.requests.borrow();
        assert_eq!(requests.len(), 4);
        // Le socle : chaque requête prolonge exactement la précédente. Le moteur n'a
        // donc à calculer que le nouveau (réponse, outil, demande, bloc neuf).
        for pair in requests.windows(2) {
            let (a, b) = (pair[0].thread(), pair[1].thread());
            assert_eq!(
                &b[..a.len()],
                a.as_slice(),
                "le fil doit prolonger le précédent"
            );
        }
        let last = requests[3].thread();
        assert_eq!(last[0], Message::system("STABLE_ENTITY_IDENTITY"));
        // Le rappel n'est montré qu'une fois ; les blocs sont dans les messages.
        let memory = last
            .iter()
            .filter(|m| m.text().contains("ALLOWED_MEMORY"))
            .count();
        assert_eq!(memory, 1);
        assert!(
            !last
                .iter()
                .any(|m| m.text().contains("FOREIGN_PRIVATE_MEMORY"))
        );
        for r in requests.iter() {
            assert!(r.conversation_memory_context().is_none());
            assert!(Message::check_thread(&r.thread()).is_ok());
            // La vue destinée à un pair ne porte jamais la mémoire conversationnelle.
            let sans = r.thread_without_conversation_memory();
            assert!(!sans.iter().any(|m| m.text().contains("ALLOWED_MEMORY")));
            assert!(sans.iter().any(|m| m.text().starts_with("EPHEMERAL_HOOK_")));
        }
        // Rien de cela n'entre dans le transcript sauvegardé.
        let saved = serde_json::to_string(&h.snapshot()).unwrap();
        assert!(!saved.contains("EPHEMERAL_HOOK") && !saved.contains("ALLOWED_MEMORY"));
    });
}

#[test]
fn persisted_resets_when_the_history_is_trimmed_and_stays_under_budget() {
    block_on(async {
        let (h, engine, _, _, _) = harness(ContextPlacement::Persisted, Some(2000));
        h.seed(vec![
            Message::user("obsolete history ".repeat(2048)),
            Message::assistant("old reply"),
        ]);
        h.send("current question").await;
        for r in engine.requests.borrow().iter() {
            assert!(estimate_request_tokens(r) <= 2000);
            assert!(
                r.thread()
                    .iter()
                    .any(|m| m.text().contains("ALLOWED_MEMORY")),
                "un fil réduit garde son rappel"
            );
        }
    });
}

#[test]
fn persisted_drops_old_blocks_when_rehydrating_an_identical_thread() {
    block_on(async {
        for restore in [false, true] {
            let (h, engine, _, _, _) = harness(ContextPlacement::Persisted, None);
            engine.single_turn.set(true);
            let empty = h.snapshot();
            h.send("reprends").await;
            if restore {
                h.restore(empty);
            } else {
                h.seed(Vec::new());
            }
            h.send("reprends").await;
            let requests = engine.requests.borrow();
            let thread = requests[1].thread();
            assert!(thread.contains(&Message::system("EPHEMERAL_HOOK_2")));
            assert!(!thread.contains(&Message::system("EPHEMERAL_HOOK_1")));
            assert_eq!(
                thread
                    .iter()
                    .filter(|m| m.text().contains("ALLOWED_MEMORY"))
                    .count(),
                1
            );
        }
    });
}

#[test]
fn persisted_never_takes_private_memory_across_scopes_with_the_same_question() {
    block_on(async {
        let (h, engine, _, _, _) = harness(ContextPlacement::Persisted, None);
        engine.single_turn.set(true);
        h.send("reprends").await;
        let other = ConversationMessage {
            identity: ConversationIdentity {
                scope: "other".into(),
                ..identity()
            },
            id: "message-b".into(),
            author: "fixture".into(),
            text: "reprends".into(),
        };
        h.send_conversation(other, "reprends", vec![]).await;
        let requests = engine.requests.borrow();
        assert!(
            requests[0]
                .thread()
                .iter()
                .any(|m| m.text().contains("ALLOWED_MEMORY"))
        );
        let thread = requests[1].thread();
        assert!(thread.contains(&Message::system("EPHEMERAL_HOOK_2")));
        assert!(!thread.iter().any(|m| m.text().contains("ALLOWED_MEMORY")));
        assert!(!thread.contains(&Message::system("EPHEMERAL_HOOK_1")));
    });
}
