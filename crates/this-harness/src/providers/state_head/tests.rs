use super::*;
use crate::{
    Harness, Limits, Message, Outcome, Running, Stop, ToolCall, ToolSpec, Toolbox, routing::Route,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
use this_llm_providers::{
    CredentialRef, Hub, MemoryStore, Preset, ProviderConfig, ProviderId, Secrets, SystemClock,
};
#[cfg(not(target_arch = "wasm32"))]
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixListener,
};
const KEY: &str = "synthetic-key-for-native-state-head-547";
const REF: &str = "abcde01234567890";

struct Fake {
    listener: UnixListener,
    dir: PathBuf,
}
impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
struct Graph(RefCell<Lease>);
#[async_trait(?Send)]
impl Authority for Graph {
    async fn current(&self, _: &Request) -> Option<Lease> {
        Some(self.0.borrow().clone())
    }
}
fn proof(id: &str, text: &str) -> Proof {
    Proof {
        source: Source {
            proof: id.into(),
            revision: "rev-1".into(),
            provenance: format!("doc/{id}"),
        },
        text: text.into(),
    }
}
fn graph(endpoint: PrivateUnixEndpoint) -> Rc<Graph> {
    Rc::new(Graph(RefCell::new(Lease {
        scope: Scope {
            principal: "a".into(),
            space: "b".into(),
            session: "c".into(),
            conversation: "fil".into(),
            provider: "local".into(),
            endpoint,
            manifest: ManifestV1 {
                model: "sim".into(),
                weights_digest: "fake".into(),
                tokenizer: "tok".into(),
                rope: "1".into(),
                backend: "cpu".into(),
                build: "fixture".into(),
                window: 8192,
                template: "chat".into(),
                kv_format: "f16".into(),
                kwargs: json!({"enable_thinking":false}),
            },
        },
        generation: "g".into(),
        expires: Instant::now() + Duration::from_secs(86400),
        proofs: vec![proof("a", "A depends on B."), proof("b", "Code B = 517.")],
        revoked: Cancel::new(),
    })))
}
fn transport(g: &Rc<Graph>, key: &str, mode: Mode) -> NativeTurns {
    let scope = g.0.borrow().scope.clone();
    let mut config = ProviderConfig::new(
        ProviderId::new("local").unwrap(),
        "Local",
        Preset::OpenAiCompatible,
        CredentialRef::None,
    );
    config.base_url = "http://127.0.0.1:8080/v1".into();
    config.model = Some(scope.manifest.model.clone());
    config.context_window = Some(scope.manifest.window);
    let hub = Hub::open(MemoryStore::default(), Secrets::env_only(), SystemClock).unwrap();
    hub.upsert(config.clone()).unwrap();
    let client = hub.client(&config.id).unwrap();
    NativeTurns::new(
        client,
        LocalJspace::new_authenticated_unix(scope.endpoint.clone(), key).unwrap(),
        scope,
        Policy {
            mode,
            max_proof_bytes: 65536,
            output_tokens: 48,
            reuse_slot: false,
        },
        g.clone(),
    )
    .unwrap()
}
#[cfg(not(target_arch = "wasm32"))]
fn fixture() -> (Fake, Rc<Graph>) {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().canonicalize().unwrap().join(format!(
        "h{:x}-{:x}-{:x}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let path = dir.join("child.sock");
    let listener = UnixListener::bind(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    (
        Fake { dir, listener },
        graph(PrivateUnixEndpoint::inspect(&path).unwrap()),
    )
}
fn request() -> Request {
    Request::new(
        "Règles".into(),
        vec![Message::user("Code ?")],
        vec![ToolSpec {
            name: "ping".into(),
            description: "test".into(),
            parameters: json!({"type":"object"}),
            parallel_safe: true,
        }],
    )
    .with_route(Some(Route::of("local", "sim")))
}
fn origin(d: &DeliveredReply) -> &Origin {
    d.origin.as_ref().unwrap().downcast_ref().unwrap()
}
async fn send(t: &NativeTurns, r: &Request) -> Result<DeliveredReply, Failure> {
    t.stream_delivered(r, &Cancel::new(), Rc::new(|_| {})).await
}
const COUNT: &str = "/v1/chat/completions/input_tokens";
const SAVE: &str = "/jspace/inject_knowledge";
const CHAT: &str = "/v1/chat/completions";
impl Fake {
    async fn exchange(&self, path: &str, status: u16, body: &str) -> Value {
        let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), self.listener.accept())
            .await
            .expect("expected mock request")
            .unwrap();
        let mut h = vec![];
        while !h.ends_with(b"\r\n\r\n") {
            h.push(stream.read_u8().await.unwrap());
            assert!(h.len() < 8192);
        }
        let h = String::from_utf8(h).unwrap();
        assert!(h.starts_with(&format!("POST {path} HTTP/1.1")));
        assert!(h.contains(&format!("authorization: Bearer {KEY}\r\n")));
        let len = h
            .lines()
            .find_map(|s| s.strip_prefix("content-length: "))
            .unwrap()
            .parse::<usize>()
            .unwrap();
        let mut b = vec![0; len];
        stream.read_exact(&mut b).await.unwrap();
        let v: Value = serde_json::from_slice(&b).unwrap();
        assert!(v.get("state_ref").is_none());
        let response = format!(
            "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).await.unwrap();
        v
    }
    async fn count(&self) -> Value {
        self.exchange(COUNT, 200, r#"{"input_tokens":120}"#).await
    }
    async fn save(&self) -> Value {
        self.exchange(SAVE,200,&json!({"text":format!("kv_state:{REF}"),"fact_tokens":100,"prefix_decode_calls":1,"prefix_token_count":100,"state_imported":false}).to_string()).await
    }
    async fn chat(&self, text: &str, cache: u64) -> Value {
        let part = json!({"model":"sim","choices":[{"index":0,"delta":{"content":text},"finish_reason":"stop"}],
    "timings":{"cache_n":cache,"prompt_n":120-cache,"prompt_ms":9.0,"predicted_n":1,"predicted_ms":3.0},
    "usage":{"prompt_tokens":120,"completion_tokens":1}});
        self.exchange(CHAT, 200, &format!("data: {part}\n\ndata: [DONE]\n\n"))
            .await
    }
}

#[tokio::test]
async fn paired_wire_cache_and_restart() {
    let (s, g) = fixture();
    let t = transport(&g, KEY, Mode::Text);
    let n = transport(&g, KEY, Mode::StateHead);
    let r = request();
    let server = async {
        s.count().await;
        let plain = s.chat("517", 0).await;
        assert!(plain.get("state_head").is_none());
        let counted = s.count().await;
        let prefix = s.save().await;
        let mut advised = s.chat("517", 100).await;
        assert_eq!(
            advised.as_object_mut().unwrap().remove("state_head"),
            Some(json!(REF))
        );
        assert_eq!(plain, advised);
        assert_eq!(plain, counted);
        assert_eq!(prefix["messages"], json!([plain["messages"][0]]));
        assert_eq!(
            prefix["messages"][0]["content"],
            "Règles\n\nA depends on B.\n\nCode B = 517."
        );
        for k in ["tools", "tool_choice", "chat_template_kwargs", "model"] {
            assert_eq!(plain[k], prefix[k]);
        }
        assert_eq!(prefix["extract_only"], true);
        assert!(prefix.get("fact_text").is_none());
        s.count().await;
        s.chat("517", 0).await;
        s.count().await;
        s.save().await;
        s.chat("517", 100).await;
    };
    let client = async {
        let a = send(&t, &r).await.unwrap();
        let b = send(&n, &r).await.unwrap();
        assert_eq!(a.reply.text, b.reply.text);
        assert_eq!(origin(&b).sources[1].provenance, "doc/b");
        assert_eq!(origin(&b).trace.observation, Observation::CachedPrefix);
        let miss = send(&n, &r).await.unwrap();
        assert_eq!(origin(&miss).trace.observation, Observation::ReadFullPrompt);
        assert!(origin(&miss).trace.extraction.is_none());
        assert!(!format!("{:?}", origin(&miss).trace).contains(REF));
        let restart = transport(&g, KEY, Mode::StateHead);
        assert!(
            origin(&send(&restart, &r).await.unwrap())
                .trace
                .extraction
                .is_some()
        );
    };
    tokio::join!(server, client);
}

#[tokio::test]
async fn correction_while_generating_discards_all_deltas_and_rebuilds() {
    let (s, g) = fixture();
    let n = transport(&g, KEY, Mode::StateHead);
    let r = request();
    let server = async {
        s.count().await;
        s.save().await;
        s.chat("obsolete", 100).await;
        g.0.borrow_mut().proofs.pop();
        let next = s.count().await;
        assert!(!next.to_string().contains("517"));
        s.save().await;
        s.chat("unknown", 100).await;
    };
    let shown = Rc::new(RefCell::new(String::new()));
    let copy = shown.clone();
    let cancel = Cancel::new();
    let (_, d) = tokio::join!(
        server,
        n.stream_delivered(&r, &cancel, Rc::new(move |p| copy.borrow_mut().push_str(p)))
    );
    let d = d.unwrap();
    assert_eq!(&*shown.borrow(), "unknown");
    assert!(origin(&d).trace.rebuilt);
    assert_eq!(origin(&d).sources.len(), 1);
}

#[tokio::test]
async fn scope_revision_and_route_are_fenced_before_io() {
    let (s, g) = fixture();
    let mut n = transport(&g, KEY, Mode::StateHead);
    let r = request();
    let base = g.0.borrow().clone();
    for change in [
        (|l: &mut Lease| l.scope.principal.push('x')) as fn(&mut Lease),
        |l| l.scope.session.push('x'),
        |l| l.scope.conversation.push('x'),
        |l| l.scope.space.push('x'),
        |l| l.scope.provider.push('x'),
        |l| l.scope.manifest.rope.push('x'),
        |l| l.scope.manifest.backend.push('x'),
        |l| l.scope.manifest.tokenizer.push('x'),
        |l| l.scope.manifest.weights_digest.push('x'),
        |l| l.proofs[0].source.revision.clear(),
        |l| l.expires = Instant::now(),
        |l| l.proofs.push(l.proofs[0].clone()),
        |l| l.generation = "a".repeat(257),
    ] {
        let mut l = base.clone();
        change(&mut l);
        g.0.replace(l);
        assert!(send(&n, &r).await.is_err());
    }
    g.0.replace(base);
    for route in [Route::of("peer", "sim"), Route::of("local", "wrong")] {
        assert!(send(&n, &request().with_route(Some(route))).await.is_err());
    }
    assert!(
        send(
            &n,
            &request().with_conversation_memory_context(Some("old".into()))
        )
        .await
        .is_err()
    );
    n.policy.max_proof_bytes = 2;
    assert!(send(&n, &r).await.is_err());
    assert!(
        tokio::time::timeout(Duration::from_millis(5), s.listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn cancel_during_count_and_no_retry_on_malformed_extraction() {
    let (s, g) = fixture();
    let n = transport(&g, KEY, Mode::StateHead);
    let r = request();
    let cancel = Cancel::new();
    let server = async {
        let _peer = tokio::time::timeout(Duration::from_secs(10), s.listener.accept())
            .await
            .expect("expected pending request")
            .unwrap();
        cancel.cancel();
    };
    let (_, result) = tokio::join!(
        server,
        n.stream_delivered(&r, &cancel, Rc::new(|_| panic!()))
    );
    assert!(result.unwrap_err().is_aborted());
    let server = async {
        s.count().await;
        s.exchange(SAVE, 200, r#"{"text":"private-error"}"#).await;
    };
    let (_, result) = tokio::join!(server, send(&n, &r));
    assert!(!format!("{:?}", result.unwrap_err()).contains("private-error"));
}

struct NoTools;
#[async_trait(?Send)]
impl Toolbox for NoTools {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![]
    }
    async fn call(&self, _: &ToolCall) -> Outcome {
        unreachable!()
    }
}

#[tokio::test]
async fn real_harness_with_fake_engine() {
    let (s, g) = fixture();
    let n = transport(&g, KEY, Mode::StateHead);
    let harness = Harness::new(
        "Règles",
        Limits::default(),
        Rc::new(n),
        Rc::new(NoTools),
        |_| {},
    );
    let server = async {
        s.count().await;
        s.save().await;
        s.chat("517", 100).await;
    };
    let (_, done) = tokio::join!(server, harness.send("code ?"));
    assert_eq!(done, Running::Ran(Stop::Done));
    assert_eq!(harness.transcript().last().unwrap().text(), "517");
    assert!(
        !harness
            .transcript()
            .iter()
            .any(|m| m.text().contains("depends"))
    );
}

#[tokio::test]
async fn revocation_interrupts_pending_generation() {
    let (s, g) = fixture();
    let t = transport(&g, KEY, Mode::StateHead);
    let r = request();
    let server = async {
        s.count().await;
        s.save().await;
        let _held = tokio::time::timeout(Duration::from_secs(10), s.listener.accept())
            .await
            .expect("expected pending request")
            .unwrap();
        {
            let mut l = g.0.borrow_mut();
            l.revoked.cancel();
            l.generation = "g2".into();
            l.revoked = Cancel::new();
            l.proofs.clear();
        }
        let count = s.count().await;
        assert!(!count.to_string().contains("517"));
        let chat = s.chat("unknown", 0).await;
        assert!(chat.get("state_head").is_none());
    };
    let (_, d) = tokio::join!(server, send(&t, &r));
    let d = d.unwrap();
    assert!(origin(&d).sources.is_empty());
    assert_eq!(origin(&d).trace.observation, Observation::NoEvidence);
}

#[tokio::test]
async fn changed_revision_identical_text_and_changed_tools_invalidate_cache() {
    let (s, g) = fixture();
    let t = transport(&g, KEY, Mode::StateHead);
    let r = request();
    let server = async {
        for _ in 0..3 {
            s.count().await;
            s.save().await;
            s.chat("517", 100).await;
        }
    };
    let client = async {
        send(&t, &r).await.unwrap();
        g.0.borrow_mut().proofs[1].source.revision = "rev-2".into();
        let d = send(&t, &r).await.unwrap();
        assert_eq!(origin(&d).sources[1].revision, "rev-2");
        send(
            &t,
            &Request::new("Règles".into(), vec![Message::user("Code ?")], vec![]),
        )
        .await
        .unwrap();
    };
    tokio::join!(server, client);
}

mod qualification;

#[tokio::test]
async fn atelier_native_delivery_binds_owner_conversation_and_tools() {
    let (s, g) = fixture();
    let t = transport(&g, KEY, Mode::StateHead);
    let r = request();
    let owner = g.0.borrow().scope.clone();
    let tools = r.openai_tools().unwrap();
    let messages = r.openai_messages();
    let input = || AtelierTurn {
        owner: &owner,
        provider_id: "local",
        model: "sim",
        session_id: "c",
        conversation_id: "fil",
        fallback: false,
        provider_validated_context: false,
        conversation_memory: None,
        messages: &messages,
        tools: &tools,
    };
    let injected = json!([{"role":"user","content":"x","state_head":"bad"}]);
    let cancel = Cancel::new();
    for invalid in [
        AtelierTurn {
            provider_id: "pair:x",
            ..input()
        },
        AtelierTurn {
            conversation_id: "other",
            ..input()
        },
        AtelierTurn {
            fallback: true,
            ..input()
        },
        AtelierTurn {
            messages: &injected,
            ..input()
        },
        AtelierTurn {
            conversation_memory: Some("stale"),
            ..input()
        },
    ] {
        assert!(
            t.deliver_atelier(invalid, &cancel, Rc::new(|_| panic!()))
                .await
                .is_err()
        );
    }
    let engine = async {
        s.count().await;
        let saved = s.save().await;
        let chat = s.chat("517", 100).await;
        assert_eq!(saved["tools"], tools);
        assert_eq!(chat["messages"][1], messages[1]);
    };
    let (_, d) = tokio::join!(engine, t.deliver_atelier(input(), &cancel, Rc::new(|_| {})));
    let delivered = d.unwrap();
    assert!(origin(&delivered).scope == owner);
}
