//! `ProviderClient::engine_call` reaches the ROOT of the engine (`/props`, `/slots/N?action=…`),
//! not its `/v1` API: prefix-cache operations are not turns. Checked against a real local
//! server: the path drops `/v1`, the key travels as for a turn, a JSON body is sent, an error
//! status is returned to the caller (not turned into an error), an unreadable body reads as
//! `Null`, and only a transport failure is an error.

#![cfg(feature = "http")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use this_llm::{CredentialRef, Preset};
use this_llm_providers::{
    Hub, MemoryStore, ProviderClient, ProviderConfig, ProviderId, Secrets, declared_engine_slots,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const KEY: &str = "sk-TESTKEY-engine-call-0123456789";

/// What the engine received: the request line, whether it carried the key, and the body.
#[derive(Clone, Debug, Default)]
struct Seen {
    line: String,
    with_key: bool,
    body: String,
}

/// Answers every request with `status` and the raw `body`.
async fn engine(status: u16, body: &'static str) -> (ProviderClient, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorded = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let recorded = recorded.clone();
            tokio::spawn(async move {
                // Read until the headers are complete and the announced body has arrived.
                let mut raw = Vec::new();
                let mut buffer = [0u8; 4096];
                loop {
                    let read = socket.read(&mut buffer).await.unwrap_or(0);
                    if read == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buffer[..read]);
                    let text = String::from_utf8_lossy(&raw).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let length = text[..end]
                            .lines()
                            .find_map(|l| {
                                let (name, value) = l.split_once(':')?;
                                name.eq_ignore_ascii_case("content-length")
                                    .then(|| value.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                        if raw.len() >= end + 4 + length {
                            break;
                        }
                    }
                }
                let request = String::from_utf8_lossy(&raw).to_string();
                recorded.lock().unwrap().push(Seen {
                    line: request.lines().next().unwrap_or_default().to_string(),
                    with_key: request.contains(KEY),
                    body: request
                        .split_once("\r\n\r\n")
                        .map(|(_, b)| b.to_string())
                        .unwrap_or_default(),
                });
                let response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (client(&format!("{origin}/v1")), seen)
}

fn client(base_url: &str) -> ProviderClient {
    let id = ProviderId::new("local").unwrap();
    let mut config = ProviderConfig::new(
        id.clone(),
        "Moteur local",
        Preset::OpenAiCompatible,
        CredentialRef::Vault("k".to_string()),
    );
    config.base_url = base_url.to_string();
    struct Day;
    impl this_llm_providers::Clock for Day {
        fn day(&self) -> u64 {
            20_000
        }
    }
    let hub = Hub::open(
        MemoryStore::default(),
        Secrets::with_vault(|_| Some(KEY.to_string())),
        Day,
    )
    .unwrap();
    hub.upsert(config).unwrap();
    hub.client(&id).expect("client")
}

#[tokio::test]
async fn l_appel_vise_la_racine_du_moteur_avec_la_cle() {
    let (client, seen) = engine(200, r#"{"total_slots":4}"#).await;
    let (statut, corps) = client
        .engine_call(reqwest::Method::GET, "props", None, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(statut, 200);
    assert_eq!(corps, json!({"total_slots": 4}));
    assert_eq!(
        declared_engine_slots(statut, &corps).map(|n| n.get()),
        Some(4)
    );
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].line, "GET /props HTTP/1.1",
        "le suffixe /v1 est retiré"
    );
    assert!(seen[0].with_key, "la clé voyage comme pour un tour");
}

#[tokio::test]
async fn le_corps_json_part_et_un_statut_d_erreur_revient_a_l_appelant() {
    let (client, seen) = engine(500, r#"{"error":"slot busy"}"#).await;
    let (statut, corps) = client
        .engine_call(
            reqwest::Method::POST,
            "slots/0?action=save",
            Some(json!({"filename": "atelier.bin"})),
            Duration::from_secs(5),
        )
        .await
        .expect("un statut d'erreur n'est pas une erreur de transport");
    assert_eq!(statut, 500);
    assert_eq!(corps["error"], "slot busy");
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].line, "POST /slots/0?action=save HTTP/1.1");
    assert_eq!(
        serde_json::from_str::<Value>(&seen[0].body).unwrap(),
        json!({"filename": "atelier.bin"})
    );
}

#[tokio::test]
async fn un_corps_illisible_se_lit_null() {
    let (client, _) = engine(200, "pas du json").await;
    let (statut, corps) = client
        .engine_call(reqwest::Method::GET, "props", None, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(statut, 200);
    assert_eq!(corps, Value::Null);
    assert_eq!(declared_engine_slots(statut, &corps), None);
}

#[tokio::test]
async fn une_base_sans_v1_garde_sa_racine() {
    // A base configured WITHOUT `/v1`: the path is appended to it unchanged.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<String>();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buffer = [0u8; 4096];
        let read = socket.read(&mut buffer).await.unwrap_or(0);
        let line = String::from_utf8_lossy(&buffer[..read])
            .lines()
            .next()
            .unwrap_or_default()
            .to_string();
        let _ = socket
            .write_all(b"HTTP/1.1 200 X\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
            .await;
        let _ = tx.send(line);
    });
    let racine = client(&format!("http://{address}"));
    let (statut, _) = racine
        .engine_call(reqwest::Method::GET, "slots", None, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(statut, 200);
    assert_eq!(rx.await.unwrap(), "GET /slots HTTP/1.1");
}

#[tokio::test]
async fn seul_un_echec_de_transport_est_une_erreur() {
    // A port that was bound then released: nothing listens there any more.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let client = client(&format!("http://{address}/v1"));
    assert!(
        client
            .engine_call(reqwest::Method::GET, "props", None, Duration::from_secs(2))
            .await
            .is_err()
    );
}
