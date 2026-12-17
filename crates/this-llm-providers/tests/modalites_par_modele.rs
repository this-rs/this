//! What a model reads is the MODEL's word, not the provider's: checked on the socket.
//!
//! A stand-in engine announces the catalogue a llama.cpp relay really answered (two models
//! that see, one that hears, behind ONE provider) and keeps every `POST` it receives. The
//! tests read back what left — or that nothing did.

#![cfg(feature = "http")]

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use this_llm::{CredentialRef, Preset};
use this_llm_providers::{
    Clock, Hub, MemoryStore, ProviderConfig, ProviderError, ProviderId, Secrets, TurnRequest,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct FixedClock;

impl Clock for FixedClock {
    fn day(&self) -> u64 {
        20_000
    }
}

/// What the engine received: how many times its catalogue was asked, and every posted body.
#[derive(Default)]
struct Seen {
    catalogue_asked: usize,
    posted: Vec<Value>,
}

type Shared = Arc<Mutex<Seen>>;

/// The `/v1/models` answer measured on the relay, trimmed to what is read.
fn catalogue() -> Value {
    json!({"object": "list", "data": [
        {"id": "inkling-2-mini-uncensored",
         "architecture": {"input_modalities": ["text", "image", "video"],
                          "output_modalities": ["text"]},
         "meta": {"n_ctx": 524288, "n_ctx_train": 1048576}},
        {"id": "qwen4-35b-a3b",
         "architecture": {"input_modalities": ["text", "image", "video"],
                          "output_modalities": ["text"]},
         "meta": {"n_ctx": 131072, "n_ctx_train": 1048576}},
        {"id": "voxtral-mini-3b",
         "architecture": {"input_modalities": ["text", "audio"],
                          "output_modalities": ["text"]},
         "meta": {"n_ctx": 8192}},
        {"id": "silent-model", "meta": {"n_ctx": 8192}},
    ]})
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

async fn engine(listener: TcpListener, seen: Shared) {
    loop {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let seen = seen.clone();
        tokio::spawn(async move {
            let mut raw = Vec::new();
            let mut chunk = [0u8; 65536];
            let mut body_at = None;
            loop {
                let read = socket.read(&mut chunk).await.unwrap_or(0);
                if read == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..read]);
                if let Some(end) = find(&raw, b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    body_at = Some(end + 4);
                    if raw.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            let answer = if raw.starts_with(b"GET /v1/models") {
                seen.lock().unwrap().catalogue_asked += 1;
                catalogue().to_string()
            } else {
                if let Some(at) = body_at
                    && let Ok(body) = serde_json::from_slice::<Value>(&raw[at..])
                {
                    seen.lock().unwrap().posted.push(body);
                }
                json!({
                    "choices": [{"message": {"role": "assistant", "content": "vu"}, "finish_reason": "stop"}],
                    "usage": {"prompt_tokens": 10, "completion_tokens": 1}
                })
                .to_string()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        });
    }
}

/// One provider in front of the engine; `shape` sets what the test is about.
async fn start(shape: impl FnOnce(&mut ProviderConfig)) -> (Hub, ProviderId, Shared) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("port libre");
    let address = listener.local_addr().expect("adresse locale");
    let seen: Shared = Arc::default();
    tokio::spawn(engine(listener, seen.clone()));
    let id = ProviderId::new("relais").unwrap();
    let mut config = ProviderConfig::new(
        id.clone(),
        "Relais de test",
        Preset::OpenAiCompatible,
        CredentialRef::None,
    );
    config.base_url = format!("http://{address}/v1");
    shape(&mut config);
    let hub = Hub::open(MemoryStore::default(), Secrets::env_only(), FixedClock).unwrap();
    hub.upsert(config).unwrap();
    hub.set_active(Some(&id)).unwrap();
    (hub, id, seen)
}

fn with_image() -> Value {
    json!([
        { "role": "user", "content": "que vois-tu ?", "images": [
            { "mime": "image/png", "source": { "base64": "AAAA" }, "name": "photo.png" }
        ] },
    ])
}

fn with_sound() -> Value {
    json!([
        { "role": "user", "content": "écoute", "audio": [
            { "mime": "audio/wav", "source": { "base64": "UklGRg==" }, "duration_ms": 1000 }
        ] },
    ])
}

fn turn(messages: Value, model: &str) -> TurnRequest {
    let mut request = TurnRequest::new(messages);
    request.model = Some(model.to_string());
    request.max_output_tokens = Some(64);
    request
}

#[tokio::test]
async fn a_model_that_announces_images_reads_them_behind_a_provider_declared_blind() {
    let (hub, id, seen) = start(|config| config.vision = Some(false)).await;
    hub.client(&id)
        .unwrap()
        .send_turn(turn(with_image(), "qwen4-35b-a3b"))
        .await
        .expect("le modèle voit : l'image part");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.posted.len(), 1);
    assert_eq!(seen.posted[0]["model"], "qwen4-35b-a3b");
    assert_eq!(
        seen.posted[0]["messages"][0]["content"][1]["type"],
        "image_url"
    );
}

#[tokio::test]
async fn a_model_that_announces_no_image_refuses_them_behind_a_provider_declared_seeing() {
    let (hub, id, seen) = start(|config| config.vision = Some(true)).await;
    let error = hub
        .client(&id)
        .unwrap()
        .send_turn(turn(with_image(), "voxtral-mini-3b"))
        .await
        .unwrap_err();
    assert!(matches!(error, ProviderError::Images(_)), "{error}");
    let said = error.to_string();
    // The refusal names the model and what it announced: the remedy is another model.
    assert!(
        said.contains("voxtral-mini-3b") && said.contains("text, audio"),
        "{said}"
    );
    assert!(seen.lock().unwrap().posted.is_empty());
}

#[tokio::test]
async fn the_same_provider_sends_a_sound_to_the_model_that_hears_and_not_to_the_one_that_sees() {
    let (hub, id, seen) = start(|config| config.audio = Some(false)).await;
    let client = hub.client(&id).unwrap();
    client
        .send_turn(turn(with_sound(), "voxtral-mini-3b"))
        .await
        .expect("le modèle entend : le son part");
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.posted.len(), 1);
        assert_eq!(
            seen.posted[0]["messages"][0]["content"][1]["type"],
            "input_audio"
        );
    }
    let error = client
        .send_turn(turn(with_sound(), "qwen4-35b-a3b"))
        .await
        .unwrap_err();
    assert!(matches!(error, ProviderError::Audio(_)), "{error}");
    assert!(error.to_string().contains("qwen4-35b-a3b"), "{error}");
    assert_eq!(
        seen.lock().unwrap().posted.len(),
        1,
        "rien de plus n'est parti"
    );
}

#[tokio::test]
async fn a_model_that_announces_nothing_leaves_the_answer_to_the_provider() {
    // Declared blind: refused, with the provider's own reason.
    let (hub, id, seen) = start(|config| config.vision = Some(false)).await;
    let error = hub
        .client(&id)
        .unwrap()
        .send_turn(turn(with_image(), "silent-model"))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("vision: false"), "{error}");
    assert!(seen.lock().unwrap().posted.is_empty());

    // Nobody knows: the image is sent, the engine answers for itself.
    let (hub, id, seen) = start(|_| {}).await;
    hub.client(&id)
        .unwrap()
        .send_turn(turn(with_image(), "silent-model"))
        .await
        .expect("inconnu des deux côtés : l'image part");
    assert_eq!(seen.lock().unwrap().posted.len(), 1);
}

#[tokio::test]
async fn a_turn_that_needs_no_catalogue_does_not_ask_it_for_the_modalities() {
    // A named model with a configured window: no `/models` round trip per turn. The
    // provider setting then decides alone — even though the catalogue would have said yes.
    let (hub, id, seen) = start(|config| {
        config.model = Some("qwen4-35b-a3b".into());
        config.context_window = Some(8192);
        config.vision = Some(false);
    })
    .await;
    let client = hub.client(&id).unwrap();
    let error = client
        .send_turn(TurnRequest::new(with_image()))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("vision: false"), "{error}");
    client
        .send_turn(TurnRequest::new(
            json!([{ "role": "user", "content": "bonjour" }]),
        ))
        .await
        .expect("tour texte");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.catalogue_asked, 0, "aucun appel réseau ajouté");
    assert_eq!(seen.posted.len(), 1);
}
