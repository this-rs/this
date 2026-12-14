//! An explicit single-tenant, loopback-only experiment against llama-obrain.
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

/// The host must own the single-tenant process on this address. Binding to
/// loopback does not authenticate another local process or isolate its cache.
pub struct LocalJspace {
    endpoint: LocalEndpoint,
    http: reqwest::Client,
}

impl LocalJspace {
    pub fn new(endpoint: LocalEndpoint) -> Result<Self, RecallError> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| RecallError::Transport)?;
        Ok(Self { endpoint, http })
    }

    pub fn endpoint(&self) -> LocalEndpoint {
        self.endpoint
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
        if state_ref.len() != 16
            || !state_ref
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || prompt.trim().is_empty()
            || prompt.len() > MAX_QUERY_BYTES
            || !(1..=MAX_GENERATE).contains(&n_generate)
        {
            return Err(RecallError::Input);
        }
        let mut response = self
            .http
            .post(format!(
                "http://{}/jspace/inject_knowledge",
                self.endpoint.0
            ))
            .json(&Request {
                state_ref,
                prompt,
                n_generate,
            })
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
        let received: Receipt =
            serde_json::from_slice(&bytes).map_err(|_| RecallError::Protocol)?;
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
}
