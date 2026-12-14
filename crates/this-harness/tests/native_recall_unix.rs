#![cfg(all(feature = "providers", unix, not(target_arch = "wasm32")))]

use std::{
    fs::{self, DirBuilder, Permissions},
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use this_harness::native_recall::{
    LocalJspace, PrivateUnixEndpoint, RecallBinding, RecallError, ResumeError,
    resume_selected_async,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixListener,
};

const EXAMPLE_KEY: &str = "synthetic-unauthenticated-fixture-key";
const ASK: &str = "The registered label is";

struct Temporary(PathBuf);

impl Temporary {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "au-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn bind(path: &Path) -> UnixListener {
    let listener = UnixListener::bind(path).unwrap();
    fs::set_permissions(path, Permissions::from_mode(0o700)).unwrap();
    listener
}

#[tokio::test]
async fn only_a_private_socket_and_current_filesystem_identity_are_admitted() {
    let directory = Temporary::new();
    let socket = directory.0.join("engine.sock");
    let listener = bind(&socket);
    let endpoint = PrivateUnixEndpoint::inspect(&socket).unwrap();
    let alias = directory.0.join("alias.sock");
    symlink(&socket, &alias).unwrap();
    assert!(matches!(
        PrivateUnixEndpoint::inspect(&alias),
        Err(RecallError::Endpoint)
    ));
    fs::set_permissions(&directory.0, Permissions::from_mode(0o750)).unwrap();
    assert!(matches!(
        PrivateUnixEndpoint::inspect(&socket),
        Err(RecallError::Endpoint)
    ));
    fs::set_permissions(&directory.0, Permissions::from_mode(0o700)).unwrap();
    let client = LocalJspace::new_authenticated_unix(endpoint, EXAMPLE_KEY).unwrap();
    std::fs::rename(&socket, directory.0.join("retired.sock")).unwrap();
    let _replacement = bind(&socket);
    assert!(matches!(
        client.resume("1234567890abcdef", ASK, 1).await,
        Err(RecallError::Endpoint)
    ));
    drop(listener);
}

#[tokio::test]
async fn authorization_travels_only_to_the_socket_and_401_is_not_native() {
    let directory = Temporary::new();
    let socket = directory.0.join("engine.sock");
    let listener = bind(&socket);
    let endpoint = PrivateUnixEndpoint::inspect(&socket).unwrap();
    let client = LocalJspace::new_authenticated_unix(endpoint, EXAMPLE_KEY).unwrap();
    let server = async {
        let (mut peer, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        loop {
            let b = peer.read_u8().await.unwrap();
            bytes.push(b);
            assert!(bytes.len() < 4096);
            if bytes.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let headers = String::from_utf8(bytes).unwrap();
        assert!(headers.starts_with("POST /jspace/inject_knowledge HTTP/1.1\r\n"));
        assert!(headers.lines().any(|header| {
            header.split_once(": ").is_some_and(|(key, value)| {
                key.eq_ignore_ascii_case("authorization")
                    && value.strip_prefix("Bearer ") == Some(EXAMPLE_KEY)
            })
        }));
        peer.write_all(
            b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
    };
    let (answer, ()) = tokio::join!(client.resume("1234567890abcdef", ASK, 1), server);
    assert!(matches!(answer, Err(RecallError::Http(401))));
}

#[tokio::test]
#[ignore = "requires an authenticated local engine with a synthetic blue label state"]
async fn live_qualified_unix_receipt() {
    let endpoint =
        PrivateUnixEndpoint::inspect(Path::new(&std::env::var("THIS_JSPACE_SOCKET").unwrap()))
            .unwrap();
    let token = fs::read_to_string(std::env::var("THIS_JSPACE_KEY_FILE").unwrap()).unwrap();
    let state_ref = std::env::var("THIS_JSPACE_REF").unwrap();
    let client = LocalJspace::new_authenticated_unix(endpoint.clone(), token.trim()).unwrap();
    let rejected = LocalJspace::new_authenticated_unix(endpoint.clone(), EXAMPLE_KEY).unwrap();
    let selected = RecallBinding {
        principal: "owner".into(),
        space: "synthetic".into(),
        session: "one".into(),
        proof: "observation".into(),
        revision: "f".repeat(64),
        state_ref,
        endpoint,
    };
    assert!(matches!(
        resume_selected_async(&rejected, &selected, ASK, 1, async || Some(
            selected.clone()
        ))
        .await,
        Err(ResumeError::Engine(RecallError::Http(401)))
    ));
    let result = resume_selected_async(&client, &selected, ASK, 1, async || Some(selected.clone()))
        .await
        .expect("authenticated native receipt");
    assert_eq!(result.text.trim(), "blue");
}
