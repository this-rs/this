#![cfg(feature = "http")]

use serde_json::{Value, json};
use this_llm::{CredentialRef, Preset};
use this_llm_providers::{
    Hub, MemoryStore, ProviderConfig, ProviderError, ProviderId, Secrets, SystemClock, TurnRequest,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

async fn exchange(listener: &TcpListener, path: &str, mime: &str, response: &str) -> Value {
    let (socket, _) = listener.accept().await.unwrap();
    let mut socket = BufReader::new(socket);
    let mut line = String::new();
    socket.read_line(&mut line).await.unwrap();
    assert_eq!(line.split_whitespace().nth(1), Some(path));
    let mut length = 0;
    loop {
        line.clear();
        socket.read_line(&mut line).await.unwrap();
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    socket.read_exact(&mut body).await.unwrap();
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        response.len()
    );
    socket.write_all(header.as_bytes()).await.unwrap();
    socket.write_all(response.as_bytes()).await.unwrap();
    if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    }
}

async fn qualify(slot: u32, input: u32) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let id = ProviderId::new("inkling-test").unwrap();
    let mut config = ProviderConfig::new(
        id.clone(),
        "Inkling test",
        Preset::OpenAiCompatible,
        CredentialRef::None,
    );
    config.base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    config.model = Some("inkling-2-mini".to_string());
    let hub = Hub::open(MemoryStore::default(), Secrets::env_only(), SystemClock).unwrap();
    hub.upsert(config).unwrap();
    let client = hub.client(&id).unwrap();

    let path = "/v1/chat/completions";
    let expected = tokio::spawn(async move {
        exchange(
            &listener,
            "/v1/models",
            "application/json",
            &json!({"data": [{"id": "inkling-2-mini", "meta": {"n_ctx": slot, "n_ctx_train": 1_048_576}}]}).to_string(),
        ).await;
        if slot < 1_048_576 {
            return;
        }
        let checked = exchange(
            &listener,
            "/v1/chat/completions/input_tokens",
            "application/json",
            &json!({"input_tokens": input}).to_string(),
        )
        .await;
        assert_eq!(checked["cache_prompt"], true);
        assert_eq!(checked["stream_options"]["include_usage"], true);
        if input < 1_048_576 {
            let body = exchange(
                &listener,
                path,
                "text/event-stream",
                concat!(
                    "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"x\"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: {\"choices\":[],\"usage\":{\"prompt_tokens_details\":{\"cached_tokens\":1048510}}}\n\n",
                    "data: [DONE]\n\n"
                ),
            ).await;
            assert_eq!(body["messages"], checked["messages"]);
            assert_eq!(body["max_tokens"], 1_048_576 - input);
            assert_eq!(body["cache_prompt"], true);
        }
    });

    let request = TurnRequest::new(json!([{"role":"user","content":"test"}]));
    let result = client
        .open_turn_with_context_validation(request, true)
        .await;
    if slot < 1_048_576 {
        assert!(
            matches!(result, Err(ProviderError::Context { needed: 1_048_576, window }) if window == slot)
        );
    } else if input >= slot {
        assert!(
            matches!(result, Err(ProviderError::ExactContextOverflow { needed, window })
            if needed == input && window == slot)
        );
    } else {
        let mut turn = result.unwrap();
        while turn.next().await.unwrap().is_some() {}
        assert!(turn.first_generated().is_some());
        assert_eq!(turn.cached_input_tokens(), Some(1_048_510));
        assert_eq!(turn.complete().unwrap().content, "ok");
    }
    expected.await.unwrap();
}

#[tokio::test]
async fn utilise_le_comptage_exact_et_la_place_restante() {
    qualify(1_048_576, 1_048_512).await;
}

#[tokio::test]
async fn refuse_un_prompt_sans_place_de_sortie_avant_generation() {
    qualify(1_048_576, 1_048_576).await;
}

#[tokio::test]
async fn refuse_le_grand_contexte_si_le_slot_a_retreci() {
    qualify(65_536, 1_048_512).await;
}

#[tokio::test]
async fn la_reflexion_se_lit_en_flux_et_reste_hors_de_la_reponse() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let id = ProviderId::new("reflexion-test").unwrap();
    let mut config = ProviderConfig::new(
        id.clone(),
        "Réflexion test",
        Preset::OpenAiCompatible,
        CredentialRef::None,
    );
    config.base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    config.model = Some("modele".to_string());
    let hub = Hub::open(MemoryStore::default(), Secrets::env_only(), SystemClock).unwrap();
    hub.upsert(config).unwrap();
    let client = hub.client(&id).unwrap();
    let serveur = tokio::spawn(async move {
        exchange(
            &listener,
            "/v1/models",
            "application/json",
            &json!({"data": [{"id": "modele"}]}).to_string(),
        )
        .await;
        exchange(
            &listener,
            "/v1/chat/completions",
            "text/event-stream",
            concat!(
                "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Je pèse \"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"reasoning\":\"deux pistes.\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"Réponse.\"},\"finish_reason\":\"stop\"}]}\n\n",
                "data: [DONE]\n\n"
            ),
        )
        .await;
    });

    let mut turn = client
        .open_turn(TurnRequest::new(json!([{"role":"user","content":"test"}])))
        .await
        .unwrap();
    let mut reflexion = String::new();
    let mut texte = String::new();
    while let Some(morceau) = turn.next().await.unwrap() {
        texte.push_str(&morceau);
        if let Some(piece) = turn.take_reasoning() {
            reflexion.push_str(&piece);
        }
    }
    if let Some(piece) = turn.take_reasoning() {
        reflexion.push_str(&piece);
    }
    assert_eq!(reflexion, "Je pèse deux pistes.");
    assert_eq!(texte, "Réponse.");
    assert_eq!(turn.complete().unwrap().content, "Réponse.");
    serveur.await.unwrap();
}
