//! A long answer is not a dead answer.
//!
//! Measured on 07/11/2026: the Atelier's turns stopped by themselves. The engine (llama-server,
//! 262144 tokens per slot) was far from full; the client carried `reqwest`'s TOTAL timeout
//! (`timeout_secs` = 120), which also bounds the streamed body. A local engine writing 4096
//! tokens at 53 tok/s needs 77 s for the output alone, plus the prompt: past 120 s the turn was
//! cut while the engine was still talking.
//!
//! These tests pin the contract: `timeout_secs` is the longest SILENCE tolerated, never the
//! length of a turn.

#![cfg(feature = "http")]

use std::time::{Duration, Instant};

use serde_json::json;
use this_llm::{CredentialRef, Preset};
use this_llm_providers::{
    Clock, Hub, MemoryStore, ProviderConfig, ProviderId, Secrets, TurnRequest,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct FixedClock;

impl Clock for FixedClock {
    fn day(&self) -> u64 {
        20_000
    }
}

/// How the stand-in engine behaves on `POST /v1/chat/completions`.
#[derive(Clone, Copy)]
enum Pace {
    /// `pieces` chunks, one every `gap`: alive all along, long in total.
    Steady { pieces: usize, gap: Duration },
    /// Headers, then nothing for `mute`, then one piece.
    Mute { mute: Duration },
    /// ONE tool call written in `pieces` argument fragments, one every `gap`, and no text
    /// at all: a model writing a whole module through a tool.
    ToolFragments { pieces: usize, gap: Duration },
    /// Only `: keep-alive` comments, one every `gap`, then one piece.
    KeepAlive { comments: usize, gap: Duration },
    /// `rounds` times: two `: keep-alive` comments then one text piece, one write every
    /// `gap`. Comments in between, but progress all along.
    Interleaved { rounds: usize, gap: Duration },
}

async fn read_request(socket: &mut TcpStream) -> String {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let read = socket.read(&mut chunk).await.unwrap_or(0);
        if read == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&raw);
        if let Some(end) = text.find("\r\n\r\n") {
            let length = text[..end]
                .to_ascii_lowercase()
                .lines()
                .find_map(|line| line.strip_prefix("content-length:").map(str::to_string))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if raw.len() >= end + 4 + length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&raw).to_string()
}

fn event(content: &str, finish: Option<&str>) -> String {
    let body =
        json!({"choices": [{"index": 0, "delta": {"content": content}, "finish_reason": finish}]});
    format!("data: {body}\n\n")
}

/// A tool call fragment: the name comes with the first one only, as engines send it.
fn tool_event(name: Option<&str>, arguments: &str) -> String {
    let mut call = json!({"index": 0, "function": {"arguments": arguments}});
    if let Some(name) = name {
        call["id"] = json!("call_1");
        call["function"]["name"] = json!(name);
    }
    let body =
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [call]}, "finish_reason": null}]});
    format!("data: {body}\n\n")
}

async fn engine(listener: TcpListener, pace: Pace) {
    loop {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        tokio::spawn(async move {
            let request = read_request(&mut socket).await;
            if request.starts_with("GET /v1/models") {
                let body =
                    json!({"data": [{"id": "qwen-test", "meta": {"n_ctx": 262144}}]}).to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
                return;
            }
            // A streamed answer with no length: the body ends when the socket closes.
            let head =
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
            if socket.write_all(head.as_bytes()).await.is_err() {
                return;
            }
            match pace {
                Pace::Steady { pieces, gap } => {
                    for index in 0..pieces {
                        tokio::time::sleep(gap).await;
                        if socket
                            .write_all(event(&format!("m{index} "), None).as_bytes())
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                }
                Pace::Mute { mute } => {
                    tokio::time::sleep(mute).await;
                    let _ = socket.write_all(event("tard ", None).as_bytes()).await;
                }
                Pace::ToolFragments { pieces, gap } => {
                    let _ = socket
                        .write_all(tool_event(Some("write_module"), "{\"code\":\"").as_bytes())
                        .await;
                    for index in 0..pieces {
                        tokio::time::sleep(gap).await;
                        if socket
                            .write_all(tool_event(None, &format!("l{index};")).as_bytes())
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                    let _ = socket.write_all(tool_event(None, "\"}").as_bytes()).await;
                    let finish = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]});
                    let _ = socket
                        .write_all(format!("data: {finish}\n\ndata: [DONE]\n\n").as_bytes())
                        .await;
                    let _ = socket.shutdown().await;
                    return;
                }
                Pace::KeepAlive { comments, gap } => {
                    for _ in 0..comments {
                        tokio::time::sleep(gap).await;
                        if socket.write_all(b": keep-alive\n\n").await.is_err() {
                            return;
                        }
                    }
                    let _ = socket.write_all(event("enfin ", None).as_bytes()).await;
                }
                Pace::Interleaved { rounds, gap } => {
                    for index in 0..rounds {
                        for _ in 0..2 {
                            tokio::time::sleep(gap).await;
                            if socket.write_all(b": keep-alive\n\n").await.is_err() {
                                return;
                            }
                        }
                        tokio::time::sleep(gap).await;
                        let piece = event(&format!("r{index} "), None);
                        if socket.write_all(piece.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                }
            }
            let _ = socket.write_all(event("", Some("stop")).as_bytes()).await;
            let _ = socket.write_all(b"data: [DONE]\n\n").await;
            let _ = socket.shutdown().await;
        });
    }
}

async fn client_with(pace: Pace, timeout_secs: u64) -> this_llm_providers::ProviderClient {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("port libre");
    let address = listener.local_addr().expect("adresse");
    tokio::spawn(engine(listener, pace));
    let mut config = ProviderConfig::new(
        ProviderId::new("local").unwrap(),
        "Moteur lent",
        Preset::OpenAiCompatible,
        CredentialRef::None,
    );
    config.base_url = format!("http://{address}/v1");
    config.timeout_secs = timeout_secs;
    let hub = Hub::open(MemoryStore::default(), Secrets::env_only(), FixedClock).unwrap();
    hub.upsert(config.clone()).unwrap();
    hub.set_active(Some(&config.id)).unwrap();
    hub.client(&config.id).expect("client")
}

fn conversation() -> serde_json::Value {
    json!([{ "role": "user", "content": "Écris longtemps." }])
}

#[tokio::test]
async fn a_stream_longer_than_the_timeout_but_never_silent_runs_to_its_end() {
    // 8 pieces, 400 ms apart: 3.2 s in total, never more than 0.4 s of silence.
    let client = client_with(
        Pace::Steady {
            pieces: 8,
            gap: Duration::from_millis(400),
        },
        1,
    )
    .await;
    let started = Instant::now();
    let mut turn = client
        .open_turn(TurnRequest::new(conversation()))
        .await
        .expect("le tour s'ouvre");
    let mut text = String::new();
    while let Some(piece) = turn
        .next()
        .await
        .expect("aucune coupure tant que le moteur parle")
    {
        text.push_str(&piece);
    }
    assert!(
        started.elapsed() > Duration::from_secs(2),
        "le tour a bien duré plus que le délai de 1 s ({:?})",
        started.elapsed()
    );
    assert_eq!(
        text, "m0 m1 m2 m3 m4 m5 m6 m7 ",
        "toute la réponse, rien de coupé"
    );
}

#[tokio::test]
async fn a_mute_stream_is_still_cut_after_the_tolerated_silence() {
    // Headers at once, then 3 s of silence: longer than the 1 s tolerated.
    let client = client_with(
        Pace::Mute {
            mute: Duration::from_secs(3),
        },
        1,
    )
    .await;
    let started = Instant::now();
    let mut turn = client
        .open_turn(TurnRequest::new(conversation()))
        .await
        .expect("les en-têtes arrivent tout de suite");
    let mut outcome = Ok(());
    loop {
        match turn.next().await {
            Ok(Some(_)) => continue,
            Ok(None) => break,
            Err(error) => {
                outcome = Err(error);
                break;
            }
        }
    }
    assert!(outcome.is_err(), "un moteur muet reste coupé");
    assert!(
        started.elapsed() < Duration::from_millis(2_800),
        "coupé à la fin du silence toléré, pas à la fin du mutisme ({:?})",
        started.elapsed()
    );
}

/// What the native shell does around `turn.next()`: its own silence timeout. Here it is the
/// same 1 s as the client's, so a `next()` that only returned on text would trip it.
async fn next_within(turn: &mut this_llm_providers::Turn, silence: Duration) -> Option<String> {
    tokio::time::timeout(silence, turn.next())
        .await
        .expect("`next()` rend la main à chaque signe de vie, pas seulement au texte")
        .expect("aucune coupure tant que le moteur parle")
}

#[tokio::test]
async fn a_tool_call_streamed_longer_than_the_timeout_is_alive_and_joined() {
    // 8 argument fragments, 400 ms apart: 3.2 s of tool call, not one `content` piece.
    let client = client_with(
        Pace::ToolFragments {
            pieces: 8,
            gap: Duration::from_millis(400),
        },
        1,
    )
    .await;
    let started = Instant::now();
    let mut turn = client
        .open_turn(TurnRequest::new(conversation()).with_tools(json!([])))
        .await
        .expect("le tour s'ouvre");
    let mut signs = 0usize;
    let mut text = String::new();
    // Ce que l'hôte voit de l'appel PENDANT qu'il s'écrit : sa taille, lue à chaque morceau.
    let mut sizes: Vec<usize> = Vec::new();
    assert!(
        turn.tool_drafts().is_empty(),
        "rien n'est en rédaction avant le premier fragment"
    );
    while let Some(piece) = next_within(&mut turn, Duration::from_secs(1)).await {
        if piece.is_empty() {
            signs += 1;
        }
        text.push_str(&piece);
        let drafts = turn.tool_drafts();
        if let [draft] = drafts.as_slice() {
            assert_eq!((draft.index, draft.name.as_str()), (0, "write_module"));
            if sizes.last() != Some(&draft.argument_bytes) {
                sizes.push(draft.argument_bytes);
            }
        }
    }
    assert!(
        sizes.len() >= 3 && sizes.windows(2).all(|pair| pair[0] < pair[1]),
        "l'appel se voit grandir avant d'être complet ({sizes:?})"
    );
    assert!(
        started.elapsed() > Duration::from_secs(2),
        "le tour a bien duré plus que le délai de 1 s ({:?})",
        started.elapsed()
    );
    assert!(signs >= 8, "un signe de vie par fragment reçu ({signs})");
    assert_eq!(text, "", "un appel d'outil n'est pas du texte");
    let reply = turn.complete().expect("tour terminé");
    assert_eq!(reply.finish, this_llm_providers::Finish::ToolCalls);
    assert_eq!(reply.tool_calls.len(), 1);
    assert_eq!(reply.tool_calls[0]["id"], "call_1");
    assert_eq!(reply.tool_calls[0]["function"]["name"], "write_module");
    assert_eq!(
        reply.tool_calls[0]["function"]["arguments"], "{\"code\":\"l0;l1;l2;l3;l4;l5;l6;l7;\"}",
        "les fragments sont recomposés dans l'ordre"
    );
}

#[tokio::test]
async fn keep_alive_comments_are_signs_of_life() {
    // Only comments for 2.4 s, 400 ms apart, then the text.
    let client = client_with(
        Pace::KeepAlive {
            comments: 6,
            gap: Duration::from_millis(400),
        },
        1,
    )
    .await;
    let mut turn = client
        .open_turn(TurnRequest::new(conversation()))
        .await
        .expect("le tour s'ouvre");
    let mut text = String::new();
    while let Some(piece) = next_within(&mut turn, Duration::from_secs(1)).await {
        text.push_str(&piece);
    }
    assert_eq!(text, "enfin ");
}

/// B1 (V20 review): comments alone re-arm the HTTP read timeout and any silence guard around
/// `next()`. Past the no-progress limit without one `data:` event, the turn fails, and says
/// why — a live shell that only guards silence is bounded too.
#[tokio::test]
async fn comments_alone_past_the_no_progress_limit_end_in_an_explicit_error() {
    // A comment every 300 ms for 6 s; the limit is 1 s, the read timeout 5 s.
    let client = client_with(
        Pace::KeepAlive {
            comments: 20,
            gap: Duration::from_millis(300),
        },
        5,
    )
    .await;
    let started = Instant::now();
    let mut turn = client
        .open_turn(TurnRequest::new(conversation()))
        .await
        .expect("le tour s'ouvre")
        .with_no_progress_limit(Duration::from_secs(1));
    let error = loop {
        match turn.next().await {
            Ok(Some(piece)) => {
                assert!(piece.is_empty(), "aucun texte avant la borne : {piece:?}");
                assert!(
                    !turn.last_was_progress(),
                    "un commentaire n'est pas un progrès"
                );
            }
            Ok(None) => panic!("des commentaires seuls ne doivent pas aller au bout"),
            Err(error) => break error,
        }
    };
    assert_eq!(error.kind(), this_llm_providers::ErrorKind::Timeout);
    assert!(
        error.to_string().contains("aucun progrès depuis 1 s"),
        "{error}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "coupé à la borne, pas à la fin des commentaires ({:?})",
        started.elapsed()
    );
}

/// Comments in between `data:` events do not trip the no-progress limit: each event re-arms
/// it, and the turn runs to its end even when it lasts longer than the limit.
#[tokio::test]
async fn comments_interleaved_with_data_run_to_the_end() {
    // 4 rounds of (comment, comment, text) 250 ms apart: 3 s in total, an event every 750 ms.
    let client = client_with(
        Pace::Interleaved {
            rounds: 4,
            gap: Duration::from_millis(250),
        },
        5,
    )
    .await;
    let started = Instant::now();
    let mut turn = client
        .open_turn(TurnRequest::new(conversation()))
        .await
        .expect("le tour s'ouvre")
        .with_no_progress_limit(Duration::from_millis(1_500));
    let mut text = String::new();
    let mut comments = 0usize;
    while let Some(piece) = turn
        .next()
        .await
        .expect("le moteur progresse : aucune coupure")
    {
        if piece.is_empty() && !turn.last_was_progress() {
            comments += 1;
        }
        if !piece.is_empty() {
            assert!(turn.last_was_progress());
        }
        text.push_str(&piece);
    }
    assert!(
        started.elapsed() > Duration::from_millis(2_000),
        "plus long que la borne de 1,5 s ({:?})",
        started.elapsed()
    );
    assert!(
        comments >= 4,
        "les commentaires sont vus comme vie ({comments})"
    );
    assert_eq!(text, "r0 r1 r2 r3 ");
}
