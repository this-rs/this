//! An explicit single-tenant, local-only experiment against llama-obrain.
//! This is not the OpenAI transport and never falls back to another provider.

use std::{net::SocketAddr, str::FromStr, time::Duration};

use serde::{Deserialize, Serialize};

const MAX_QUERY_BYTES: usize = 8_192;
const MAX_REPLY_BYTES: usize = 65_536;
const MAX_GENERATE: u16 = 256;

/// A failed request never counts as native recall. No response body or reference
/// is carried in these errors, so callers can log the category without data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecallError {
    Endpoint,
    Input,
    Transport,
    Http(u16),
    Protocol,
}

#[derive(Debug, Deserialize)]
pub struct NativeRecall {
    pub text: String,
    pub fact_tokens: u64,
    pub ms_state_import: f64,
    pub query_decode_ms: f64,
}

#[derive(Serialize)]
struct Request<'a> {
    state_ref: &'a str,
    prompt: &'a str,
    n_generate: u16,
}

#[derive(Deserialize)]
struct Receipt {
    #[serde(flatten)]
    recall: NativeRecall,
    state_imported: bool,
    prefix_decode_calls: u64,
    prefix_token_count: u64,
}

/// A validated loopback destination. Network parsing stays in the provider.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LocalEndpoint(SocketAddr);

impl TryFrom<SocketAddr> for LocalEndpoint {
    type Error = RecallError;

    fn try_from(address: SocketAddr) -> Result<Self, Self::Error> {
        if !address.ip().is_loopback() || address.port() == 0 {
            return Err(RecallError::Endpoint);
        }
        Ok(Self(address))
    }
}

impl FromStr for LocalEndpoint {
    type Err = RecallError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value
            .parse::<SocketAddr>()
            .map_err(|_| RecallError::Endpoint)?
            .try_into()
    }
}

#[cfg(unix)]
mod unix {
    use std::{
        fs,
        os::unix::fs::{FileTypeExt, MetadataExt},
        path::{Path, PathBuf},
    };

    use super::{LocalJspace, MAX_QUERY_BYTES, RecallError, client_builder, valid_reference};
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Identity {
        device: u64,
        inode: u64,
    }

    fn identity(meta: &fs::Metadata) -> Identity {
        Identity {
            device: meta.dev(),
            inode: meta.ino(),
        }
    }

    /// A snapshot of a private, same-effective-UID directory and socket.
    /// This is **not** process attestation: only the native host supervising
    /// its own child may admit it. A same-UID attacker is not isolated.
    #[derive(Clone, PartialEq, Eq)]
    pub struct PrivateUnixEndpoint {
        socket: PathBuf,
        directory_id: Identity,
        socket_id: Identity,
        socket_change: (i64, i64),
    }

    impl PrivateUnixEndpoint {
        /// Inspect a native host-supplied path. The path's parent must already
        /// be canonical; neither the socket nor any parent alias is followed.
        /// Host convention: one fresh private directory and key per launch.
        pub fn inspect(socket: &Path) -> Result<Self, RecallError> {
            let private_parent = socket.parent().ok_or(RecallError::Endpoint)?;
            if !socket.is_absolute()
                || private_parent
                    .canonicalize()
                    .map_err(|_| RecallError::Endpoint)?
                    != private_parent
            {
                return Err(RecallError::Endpoint);
            }
            let directory =
                fs::symlink_metadata(private_parent).map_err(|_| RecallError::Endpoint)?;
            let socket_meta = fs::symlink_metadata(socket).map_err(|_| RecallError::Endpoint)?;
            // SAFETY: geteuid has no pointers, arguments, or preconditions.
            let uid = unsafe { libc::geteuid() };
            if !directory.is_dir()
                || !socket_meta.file_type().is_socket()
                || directory.uid() != uid
                || socket_meta.uid() != uid
                || directory.mode() & 0o077 != 0
                || socket_meta.mode() & 0o077 != 0
            {
                return Err(RecallError::Endpoint);
            }
            Ok(Self {
                socket: socket.to_owned(),
                directory_id: identity(&directory),
                socket_id: identity(&socket_meta),
                socket_change: (socket_meta.ctime(), socket_meta.ctime_nsec()),
            })
        }

        pub(crate) fn check(&self) -> Result<(), RecallError> {
            if Self::inspect(&self.socket)? != *self {
                return Err(RecallError::Endpoint);
            }
            Ok(())
        }
    }

    /// Opaque identifier of an extracted state, not the bytes of a KV cache.
    /// No Debug/Serialize: the application binds it to its private authority
    /// and never sends it to the UI or a provider other than this child.
    pub struct NativeStateRef(String);

    impl NativeStateRef {
        pub fn as_str(&self) -> &str {
            &self.0
        }
    }

    #[derive(Serialize)]
    struct ExtractRequest<'a> {
        fact_text: &'a str,
        extract_only: bool,
    }

    #[derive(Deserialize)]
    struct ExtractReceipt {
        text: String,
        fact_tokens: u64,
        prefix_decode_calls: u64,
        prefix_token_count: u64,
        state_imported: bool,
    }

    impl LocalJspace<PrivateUnixEndpoint> {
        pub fn check_endpoint(&self) -> Result<(), RecallError> {
            self.endpoint.check()
        }
        /// Concentrate access to the authorized child in a single socket-only
        /// client. The bearer key is never part of an endpoint or error.
        /// The trusted native owner supplies a fresh, high-entropy key.
        pub fn new_authenticated_unix(
            endpoint: PrivateUnixEndpoint,
            bearer: &str,
        ) -> Result<Self, RecallError> {
            use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
            endpoint.check()?;
            if !(32..=128).contains(&bearer.len())
                || !bearer
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err(RecallError::Input);
            }
            let mut auth = HeaderValue::from_str(&format!("Bearer {bearer}"))
                .map_err(|_| RecallError::Input)?;
            auth.set_sensitive(true);
            let mut headers = HeaderMap::new();
            headers.insert(AUTHORIZATION, auth);
            let client = client_builder()
                .unix_socket(endpoint.socket.clone())
                .default_headers(headers)
                .pool_max_idle_per_host(0)
                .build()
                .map_err(|_| RecallError::Transport)?;
            Ok(Self {
                endpoint,
                http: client,
                // Required HTTP authority. The connector uses only the Unix
                // path above; this string has no DNS/TCP fallback.
                uri: "http://localhost/jspace/inject_knowledge".into(),
                current: PrivateUnixEndpoint::check,
            })
        }

        /// Extract one bounded, already-authorized and minimized fact.
        /// Not available to the TCP experiment. No caller path, page controls,
        /// or cache bytes are sent or returned. The native owner is responsible
        /// for revocation, per-generation private cwd, and cache lifecycle.
        pub async fn extract(&self, fact: &str) -> Result<NativeStateRef, RecallError> {
            if fact.trim().is_empty() || fact.len() > MAX_QUERY_BYTES {
                return Err(RecallError::Input);
            }
            let receipt: ExtractReceipt = self
                .post(&ExtractRequest {
                    fact_text: fact,
                    extract_only: true,
                })
                .await?;
            Ok(Self::checked_extract(receipt)?.0)
        }

        pub(crate) async fn save_chat_prefix(
            &self,
            body: &serde_json::Value,
        ) -> Result<(NativeStateRef, u64), RecallError> {
            Self::checked_extract(self.post(body).await?)
        }

        fn checked_extract(receipt: ExtractReceipt) -> Result<(NativeStateRef, u64), RecallError> {
            let reference = receipt
                .text
                .strip_prefix("kv_state:")
                .filter(|reference| valid_reference(reference))
                .ok_or(RecallError::Protocol)?;
            if receipt.state_imported
                || receipt.fact_tokens == 0
                || receipt.prefix_decode_calls == 0
                || receipt.prefix_token_count != receipt.fact_tokens
            {
                return Err(RecallError::Protocol);
            }
            Ok((NativeStateRef(reference.to_owned()), receipt.fact_tokens))
        }
    }
}

#[cfg(unix)]
pub use unix::{NativeStateRef, PrivateUnixEndpoint};

fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(30))
}

/// The host must own the single-tenant process. The default loopback
/// constructor does not authenticate another process or isolate its cache;
/// native hosts can use the separate authenticated Unix constructor.
pub struct LocalJspace<E = LocalEndpoint> {
    endpoint: E,
    pub(crate) http: reqwest::Client,
    uri: String,
    current: fn(&E) -> Result<(), RecallError>,
}

impl LocalJspace {
    pub fn new(endpoint: LocalEndpoint) -> Result<Self, RecallError> {
        let http = client_builder()
            .build()
            .map_err(|_| RecallError::Transport)?;
        Ok(Self {
            endpoint,
            http,
            uri: format!("http://{}/jspace/inject_knowledge", endpoint.0),
            current: |_| Ok(()),
        })
    }
}

impl<E: Clone> LocalJspace<E> {
    pub fn endpoint(&self) -> E {
        self.endpoint.clone()
    }

    /// The caller authorizes this exact reference at this endpoint before use.
    /// No fact text is sent; the response must attest an actual import with no
    /// prefix decode. A 200 or ordinary cached prompt is not a receipt.
    pub async fn resume(
        &self,
        state_ref: &str,
        prompt: &str,
        n_generate: u16,
    ) -> Result<NativeRecall, RecallError> {
        if !valid_reference(state_ref)
            || prompt.trim().is_empty()
            || prompt.len() > MAX_QUERY_BYTES
            || !(1..=MAX_GENERATE).contains(&n_generate)
        {
            return Err(RecallError::Input);
        }
        let received: Receipt = self
            .post(&Request {
                state_ref,
                prompt,
                n_generate,
            })
            .await?;
        let receipt = received.recall;
        if !received.state_imported
            || received.prefix_decode_calls != 0
            || received.prefix_token_count != 0
            || receipt.fact_tokens == 0
            || ![receipt.ms_state_import, receipt.query_decode_ms]
                .iter()
                .all(|v| v.is_finite() && *v >= 0.0)
        {
            return Err(RecallError::Protocol);
        }
        Ok(receipt)
    }

    async fn post<T: Serialize, R: serde::de::DeserializeOwned>(
        &self,
        request: &T,
    ) -> Result<R, RecallError> {
        self.post_at(&self.uri, request).await
    }

    pub(crate) async fn post_at<T: Serialize, R: serde::de::DeserializeOwned>(
        &self,
        uri: &str,
        request: &T,
    ) -> Result<R, RecallError> {
        (self.current)(&self.endpoint)?;
        let mut response = self
            .http
            .post(uri)
            .json(request)
            .send()
            .await
            .map_err(|_| RecallError::Transport)?;
        let status = response.status();
        if !status.is_success() {
            return Err(RecallError::Http(status.as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|len| len > MAX_REPLY_BYTES as u64)
        {
            return Err(RecallError::Protocol);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| RecallError::Transport)? {
            if chunk.len() > MAX_REPLY_BYTES - bytes.len() {
                return Err(RecallError::Protocol);
            }
            bytes.extend_from_slice(&chunk);
        }
        let received = serde_json::from_slice(&bytes).map_err(|_| RecallError::Protocol)?;
        (self.current)(&self.endpoint)?;
        Ok(received)
    }
}

fn valid_reference(value: &str) -> bool {
    value.len() == 16
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
