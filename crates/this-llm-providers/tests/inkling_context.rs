#![cfg(feature = "http")]

use serde_json::{Value, json};
use this_llm::{CredentialRef, Preset};
use this_llm_providers::{
    Hub, MemoryStore, ProviderClient, ProviderConfig, ProviderError, ProviderId, ResolverMode,
    ResolverRequest, ResolverStatus, ResolverTrigger, ResolverVerdict, Secrets, SystemClock,
    TurnRequest,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

async fn exchange(listener: &TcpListener, path: &str, mime: &str, response: &str) -> Value {
    exchange_status(listener, path, mime, "200 OK", response).await
}

async fn exchange_status(
    listener: &TcpListener,
    path: &str,
    mime: &str,
    status: &str,
    response: &str,
) -> Value {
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
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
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

fn resolver_client(url: String, model: &str) -> ProviderClient {
    let id = ProviderId::new("resolver-test").unwrap();
    let mut config = ProviderConfig::new(
        id.clone(),
        "Test",
        Preset::OpenAiCompatible,
        CredentialRef::None,
    );
    config.base_url = url;
    config.model = Some(model.into());
    config.context_window = Some(1_048_576);
    let hub = Hub::open(MemoryStore::default(), Secrets::env_only(), SystemClock).unwrap();
    hub.upsert(config).unwrap();
    hub.client(&id).unwrap()
}

fn assertion() -> ResolverRequest {
    ResolverRequest {
        claim: "fait privé".into(),
        mode: ResolverMode::Doubt,
        min_doubt: 0.6,
        observe: true,
    }
}

fn question() -> TurnRequest {
    TurnRequest::new(json!([{"role":"user","content":"Vrai ou faux ?"}]))
}

#[tokio::test]
async fn le_solveur_reste_hors_du_comptage_et_le_bilan_arrive_apres_le_texte() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = resolver_client(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        "inkling-2-mini",
    );
    let server = tokio::spawn(async move {
        exchange(
            &listener,
            "/v1/models",
            "application/json",
            r#"{"data":[{"id":"inkling-2-mini","meta":{"n_ctx":1048576,"n_ctx_train":1048576}}]}"#,
        )
        .await;
        let count = exchange(
            &listener,
            "/v1/chat/completions/input_tokens",
            "application/json",
            r#"{"input_tokens":10}"#,
        )
        .await;
        assert!(count.get("obrain_resolver").is_none());
        assert!(!count.to_string().contains("fait privé"));
        let body = exchange(
            &listener, "/v1/chat/completions", "text/event-stream",
            concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"Vrai\"},\"finish_reason\":\"stop\"}]}\n\n",
                "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":1},",
                "\"obrain_resolver\":{\"status\":\"certain\",\"trigger\":\"disagreement\",\"observe\":true,",
                "\"disagreement\":true,\"conflict\":true,\"verdict\":\"ruled_out\",\"at\":6,\"text_at\":0,",
                "\"target_class\":0,\"draft_class\":1,\"bridge_us\":21,\"doubt\":0.2}}\n\n",
                "data: [DONE]\n\n"
            ),
        ).await;
        assert_eq!(body["messages"], count["messages"]);
        assert_eq!(body["timings_per_token"], true);
        assert_eq!(
            body["obrain_resolver"],
            json!({
                "claim":"fait privé", "mode":"doubt", "min_doubt":0.6, "observe":true
            })
        );
    });
    let mut turn = client
        .open_turn_with_resolver(question(), true, true, Some(&assertion()))
        .await
        .unwrap();
    assert!(turn.resolver_report().is_none());
    while turn.next().await.unwrap().is_some() {}
    let report = turn.resolver_report().unwrap();
    assert_eq!(report.status, ResolverStatus::Certain);
    assert_eq!(report.verdict, Some(ResolverVerdict::RuledOut));
    assert_eq!(report.trigger, Some(ResolverTrigger::Disagreement));
    assert!(report.observe && report.disagreement && report.conflict == Some(true));
    assert_eq!(
        (report.at, report.text_at, report.bridge_us),
        (Some(6), Some(0), Some(21))
    );
    let reply = turn.complete().unwrap();
    assert_eq!(reply.content, "Vrai");
    assert!(reply.usage_measured);
    server.await.unwrap();
}

#[tokio::test]
async fn le_bilan_sans_flux_est_facultatif_filtre_et_limite_au_tour() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = resolver_client(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        "modele",
    );
    let server = tokio::spawn(async move {
        for n in 0..3 {
            let mut answer = json!({
                "choices":[{"message":{"content":"libre"}}],
                "obrain_resolver":{"status":"error","observe":true,"error":"fait privé"}
            });
            if n == 1 {
                answer["obrain_resolver"]["status"] = json!("inconnu");
            }
            let body = exchange(
                &listener,
                "/v1/chat/completions",
                "application/json",
                &answer.to_string(),
            )
            .await;
            assert_ne!(body["stream"], true);
            if n < 2 {
                assert_eq!(body["obrain_resolver"], json!(assertion()));
            } else {
                assert!(body.get("obrain_resolver").is_none());
            }
        }
    });
    for n in 0..3 {
        let opts = (n < 2).then(assertion);
        let (reply, report) = client
            .send_turn_with_resolver(question(), opts.as_ref())
            .await
            .unwrap();
        assert_eq!(reply.content, "libre");
        if n == 0 {
            let report = report.unwrap();
            assert_eq!(report.status, ResolverStatus::Error);
            assert!(!json!(report).to_string().contains("fait privé"));
        } else {
            assert!(report.is_none());
        }
    }
    server.await.unwrap();
}

#[tokio::test]
async fn le_solveur_refuse_un_nom_dns_ou_une_affirmation_invalide_avant_envoi() {
    let client = resolver_client("http://localhost:8080/v1".into(), "modele");
    let result = client
        .send_turn_with_resolver(question(), Some(&assertion()))
        .await;
    assert!(matches!(result, Err(ProviderError::Config(_))));
    let client = resolver_client("http://127.0.0.1:8080/v1".into(), "inkling-2-mini");
    let invalid = ResolverRequest {
        min_doubt: f64::NAN,
        ..assertion()
    };
    let result = client
        .open_turn_with_resolver(question(), true, false, Some(&invalid))
        .await;
    assert!(matches!(result, Err(ProviderError::Config(_))));
}

#[tokio::test]
async fn le_refus_du_solveur_garde_les_mesures_seules_avec_et_sans_flux() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = resolver_client(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        "modele",
    );
    let server = tokio::spawn(async move {
        for (stream, needed) in [(false, 8193), (true, 8192)] {
            let body = exchange_status(
                &listener,
                "/v1/chat/completions",
                "application/json",
                "400 Bad Request",
                &json!({"error": {
                    "type":"exceed_context_size_error", "code":400, "message":"fait privé",
                    "n_prompt_tokens":needed, "n_ctx":8192
                }})
                .to_string(),
            )
            .await;
            assert_eq!(body["stream"] == true, stream);
            assert_eq!(body["obrain_resolver"], json!(assertion()));
        }
    });
    let error = client
        .send_turn_with_resolver(question(), Some(&assertion()))
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        ProviderError::ExactContextOverflow {
            needed: 8193,
            window: 8192
        }
    ));
    let result = client
        .open_turn_with_resolver(question(), false, false, Some(&assertion()))
        .await;
    assert!(matches!(
        result,
        Err(ProviderError::ExactContextOverflow {
            needed: 8192,
            window: 8192
        })
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn le_contexte_mesure_prime_sur_les_timings_repris_dans_le_refus() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = resolver_client(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        "modele",
    );
    let server = tokio::spawn(async move {
        let body = exchange_status(
            &listener,
            "/v1/chat/completions",
            "application/json",
            "400 Bad Request",
            &json!({
                "error":{"type":"exceed_context_size_error","code":400,
                         "n_prompt_tokens":8193,"n_ctx":8192,"message":"contexte dépassé"},
                "request":{"timings_per_token":true,"obrain_resolver":assertion()}
            })
            .to_string(),
        )
        .await;
        assert_eq!(body["timings_per_token"], true);
        assert_eq!(body["obrain_resolver"], json!(assertion()));
        // The listener closes here. A second request would lose the measured refusal.
    });
    let error = client
        .open_turn_with_resolver(question(), false, true, Some(&assertion()))
        .await
        .err()
        .expect("le moteur a refusé la génération");
    server.await.unwrap();
    assert!(
        matches!(
            error,
            ProviderError::ExactContextOverflow {
                needed: 8193,
                window: 8192
            }
        ),
        "{error:?}"
    );
}

#[tokio::test]
async fn le_refus_des_timings_relance_le_meme_tour_avec_ou_sans_solveur() {
    for (status, private) in [
        ("400 Bad Request", false),
        ("422 Unprocessable Entity", true),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = resolver_client(
            format!("http://{}/v1", listener.local_addr().unwrap()),
            "modele",
        );
        let server = tokio::spawn(async move {
            let mut first = exchange_status(
                &listener,
                "/v1/chat/completions",
                "application/json",
                status,
                r#"{"error":{"message":"unsupported parameter: timings_per_token"}}"#,
            )
            .await;
            assert_eq!(
                first.as_object_mut().unwrap().remove("timings_per_token"),
                Some(json!(true))
            );
            assert_eq!(
                first.get("obrain_resolver").cloned(),
                private.then(|| json!(assertion()))
            );
            let second = exchange(
                &listener,
                "/v1/chat/completions",
                "text/event-stream",
                concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: {\"obrain_resolver\":{\"status\":\"open\",\"observe\":true}}\n\n",
                    "data: [DONE]\n\n"
                ),
            ).await;
            assert_eq!(second, first);
        });
        let claim = private.then(assertion);
        let mut turn = client
            .open_turn_with_resolver(question(), false, true, claim.as_ref())
            .await
            .unwrap();
        while turn.next().await.unwrap().is_some() {}
        assert_eq!(
            turn.resolver_report().map(|r| r.status),
            private.then_some(ResolverStatus::Open)
        );
        assert_eq!(turn.complete().unwrap().content, "ok");
        server.await.unwrap();
    }
}

#[tokio::test]
async fn seul_un_refus_prive_mesure_et_coherent_permet_de_reprendre() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = resolver_client(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        "modele",
    );
    let refusal = json!({"error": {
        "type":"exceed_context_size_error", "code":400, "message":"texte du serveur",
        "n_prompt_tokens":8193, "n_ctx":8192
    }});
    let mut cases = vec![("422 Unprocessable Entity", refusal.clone())];
    for (field, invalid) in [
        ("type", json!("invalid_request_error")),
        ("code", json!(500)),
        ("n_ctx", json!(0)),
        ("n_ctx", json!(-1)),
        ("n_prompt_tokens", json!(8191)),
        ("n_prompt_tokens", json!(4294967296_u64)),
        ("n_prompt_tokens", json!("8193")),
        ("n_prompt_tokens", json!(8193.5)),
    ] {
        let mut body = refusal.clone();
        body["error"][field] = invalid;
        cases.push(("400 Bad Request", body));
    }
    cases.push(("400 Bad Request", refusal["error"].clone()));
    let private_cases = cases.len();
    cases.push(("400 Bad Request", refusal));
    let server = tokio::spawn(async move {
        for (status, body) in cases {
            exchange_status(
                &listener,
                "/v1/chat/completions",
                "application/json",
                status,
                &body.to_string(),
            )
            .await;
        }
    });
    for _ in 0..private_cases {
        let error = client
            .send_turn_with_resolver(question(), Some(&assertion()))
            .await
            .unwrap_err();
        assert!(
            matches!(error, ProviderError::Status { excerpt, .. } if excerpt == "requête avec solveur refusée")
        );
    }
    let error = client.send_turn(question()).await.unwrap_err();
    assert!(
        matches!(error, ProviderError::Status { code: 400, excerpt } if excerpt.contains("texte du serveur"))
    );
    server.await.unwrap();
}

#[tokio::test]
async fn un_renvoi_http_ne_transmet_pas_l_affirmation_et_l_erreur_ne_la_reproduit_pas() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = resolver_client(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        "modele",
    );
    let server = tokio::spawn(async move {
        exchange_status(
            &listener,
            "/v1/chat/completions",
            "application/json",
            "307 Temporary Redirect\r\nLocation: /autre",
            r#"{"error":"fait privé"}"#,
        )
        .await;
    });
    let error = client
        .send_turn_with_resolver(question(), Some(&assertion()))
        .await
        .unwrap_err();
    assert!(matches!(error, ProviderError::Status { code: 307, .. }));
    assert!(!format!("{error:?}").contains("fait privé"));
    server.await.unwrap();
}
