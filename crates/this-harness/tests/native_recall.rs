#![cfg(all(feature = "providers", not(target_arch = "wasm32")))]

use std::{cell::RefCell, future::Future};

use serde_json::{Value, json};
use this_harness::native_recall::{
    LocalEndpoint, LocalJspace, RecallBinding, RecallError, ResumeError, resume_selected,
    resume_selected_async,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

fn selected(endpoint: LocalEndpoint) -> RecallBinding {
    RecallBinding {
        principal: "owner".into(),
        space: "memo".into(),
        session: "one".into(),
        proof: "observation-7".into(),
        revision: format!("{}a", "0".repeat(63)),
        state_ref: "0123456789abcdef".into(),
        endpoint,
    }
}

fn receipt() -> Value {
    json!({"text":"the answer","fact_tokens":17,"ms_state_import":1.5,"query_decode_ms":2.0,
        "state_imported":true,"prefix_decode_calls":0,"prefix_token_count":0})
}

async fn listener() -> (TcpListener, LocalJspace, RecallBinding) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = LocalEndpoint::try_from(l.local_addr().unwrap()).unwrap();
    (l, LocalJspace::new(addr).unwrap(), selected(addr))
}

async fn serve<F, Fut>(listener: TcpListener, call: F) -> Value
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = (String, String)>,
{
    let (mut socket, _) = listener.accept().await.unwrap();
    let mut buffer = Vec::new();
    let (head_end, length) = loop {
        let mut chunk = [0; 1024];
        let n = socket.read(&mut chunk).await.unwrap();
        assert_ne!(n, 0);
        buffer.extend_from_slice(&chunk[..n]);
        if let Some(i) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = std::str::from_utf8(&buffer[..i]).unwrap();
            assert!(head.starts_with("POST /jspace/inject_knowledge HTTP/1.1\r\n"));
            let length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap();
            break (i + 4, length);
        }
    };
    let received = buffer.len();
    if received < head_end + length {
        buffer.resize(head_end + length, 0);
        socket.read_exact(&mut buffer[received..]).await.unwrap();
    }
    let request = serde_json::from_slice(&buffer[head_end..head_end + length]).unwrap();
    let (status, body) = call().await;
    socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
    request
}

#[tokio::test]
async fn selected_reference_and_no_prefix_attested_over_http() {
    let (l, engine, state) = listener().await;
    let (reply, wire) = tokio::join!(
        resume_selected(&engine, &state, "one short question", 24, || Some(
            state.clone()
        )),
        serve(l, || async { ("200 OK".into(), receipt().to_string()) }),
    );
    let reply = reply.unwrap();
    assert_eq!(reply.fact_tokens, 17);
    assert_eq!(reply.ms_state_import, 1.5);
    assert_eq!(reply.text, "the answer");
    assert_eq!(
        wire,
        json!({"state_ref":"0123456789abcdef","prompt":"one short question","n_generate":24})
    );
}

#[tokio::test]
async fn incorrect_or_missing_attestation_never_counts_as_native() {
    for case in 0..6 {
        let (l, engine, state) = listener().await;
        let mut body = receipt();
        let status = match case {
            0 => {
                body["state_imported"] = json!(false);
                "200 OK"
            }
            1 => {
                body["prefix_decode_calls"] = json!(1);
                "200 OK"
            }
            2 => {
                body["prefix_token_count"] = json!(1);
                "200 OK"
            }
            3 => {
                body.as_object_mut().unwrap().remove("state_imported");
                "200 OK"
            }
            4 => {
                body["text"] = json!("x".repeat(66_000));
                "200 OK"
            }
            _ => "409 Conflict",
        };
        let (result, _) = tokio::join!(
            resume_selected(&engine, &state, "question", 24, || Some(state.clone())),
            serve(l, || async { (status.into(), body.to_string()) }),
        );
        let expected = if case == 5 {
            RecallError::Http(409)
        } else {
            RecallError::Protocol
        };
        assert_eq!(result.unwrap_err(), ResumeError::Engine(expected));
    }
}

#[tokio::test]
async fn rejects_other_scope_and_late_correction() {
    assert!(matches!(
        "192.0.2.1:8000".parse::<LocalEndpoint>(),
        Err(RecallError::Endpoint)
    ));
    let (l, engine, state) = listener().await;
    let mut wrong = state.clone();
    wrong.space = "another".into();
    assert_eq!(
        resume_selected(&engine, &state, "question", 24, || Some(wrong.clone()))
            .await
            .unwrap_err(),
        ResumeError::StaleOrUnauthorized
    );
    let current = RefCell::new(Some(state.clone()));
    let (reply, _) = tokio::join!(
        resume_selected(&engine, &state, "question", 24, || current.borrow().clone()),
        serve(l, || async {
            current
                .borrow_mut()
                .as_mut()
                .unwrap()
                .revision
                .replace_range(63.., "b");
            ("200 OK".into(), receipt().to_string())
        }),
    );
    assert_eq!(reply.unwrap_err(), ResumeError::StaleOrUnauthorized);
}

#[tokio::test]
#[ignore = "requires a trusted local llama-obrain with a synthetic extracted state"]
async fn live_llama_obrain_receipt() {
    let addr = std::env::var("THIS_JSPACE_ADDR")
        .expect("missing local engine address")
        .parse()
        .expect("invalid local engine address");
    let engine = LocalJspace::new(addr).expect("local engine required");
    let mut binding = selected(addr);
    binding.state_ref =
        std::env::var("THIS_JSPACE_REF").expect("missing synthetic state reference");
    let reply = resume_selected(&engine, &binding, "State the remembered label.", 24, || {
        Some(binding.clone())
    })
    .await
    .expect("native import receipt required");
    assert!(reply.fact_tokens > 0);
}

#[tokio::test]
async fn async_authority_rechecks_the_whole_revision_after_io() {
    let (listener, engine, state) = listener().await;
    let current = RefCell::new(Some(state.clone()));
    let reads = std::cell::Cell::new(0);
    let (reply, _) = tokio::join!(
        resume_selected_async(&engine, &state, "question", 24, async || {
            tokio::task::yield_now().await;
            reads.set(reads.get() + 1);
            current.borrow().clone()
        }),
        serve(listener, || async {
            current
                .borrow_mut()
                .as_mut()
                .unwrap()
                .revision
                .replace_range(63.., "b");
            ("200 OK".into(), receipt().to_string())
        })
    );
    assert_eq!(reads.get(), 2);
    assert_eq!(reply.unwrap_err(), ResumeError::StaleOrUnauthorized);
}
