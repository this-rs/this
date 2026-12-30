//! Explicit, per-turn claims and the bounded metadata returned by llama-obrain.

use serde::{Deserialize, Deserializer, Serialize, de::Error};

use crate::{ConfigError, ProviderError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolverMode {
    Doubt,
    Always,
}

/// One assertion supplied by the caller, independent of the conversation history.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolverRequest {
    #[serde(deserialize_with = "claim_text")]
    pub claim: String,
    pub mode: ResolverMode,
    #[serde(deserialize_with = "threshold")]
    pub min_doubt: f64,
    pub observe: bool,
}

impl std::fmt::Debug for ResolverRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolverRequest")
            .field("mode", &self.mode)
            .field("min_doubt", &self.min_doubt)
            .field("observe", &self.observe)
            .finish_non_exhaustive()
    }
}

impl ResolverRequest {
    /// Checks the same limits as deserialization for callers constructing the request directly.
    pub fn validate(&self) -> Result<(), ProviderError> {
        validate_claim(&self.claim)?;
        validate_doubt(self.min_doubt)?;
        Ok(())
    }
}

fn validate_claim(claim: &str) -> Result<(), ConfigError> {
    if claim.trim().is_empty() || claim.len() > 4096 || claim.contains('\0') {
        return Err(ConfigError::Resolver(
            "l’affirmation du solveur doit contenir 1 à 4096 octets, sans caractère nul",
        ));
    }
    Ok(())
}

fn validate_doubt(doubt: f64) -> Result<(), ConfigError> {
    if !(0.0..=1.0).contains(&doubt) {
        return Err(ConfigError::Resolver(
            "le doute doit être compris entre 0 et 1",
        ));
    }
    Ok(())
}

fn claim_text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let claim = String::deserialize(d)?;
    validate_claim(&claim).map_err(D::Error::custom)?;
    Ok(claim)
}

fn threshold<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    let value = f64::deserialize(d)?;
    validate_doubt(value).map_err(D::Error::custom)?;
    Ok(value)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolverStatus {
    Certain,
    Open,
    Error,
    Confident,
    Blocked,
    NoAnswer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolverTrigger {
    Always,
    Doubt,
    Disagreement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolverVerdict {
    Follows,
    RuledOut,
}

/// Only typed measurements and classifications can cross into the host UI.
/// Unknown fields, including any echoed claim or diagnostic text, are discarded.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ResolverReport {
    pub status: ResolverStatus,
    pub observe: bool,
    pub trigger: Option<ResolverTrigger>,
    pub verdict: Option<ResolverVerdict>,
    #[serde(default, deserialize_with = "measured_doubt")]
    pub doubt: Option<f64>,
    #[serde(default)]
    pub disagreement: bool,
    pub conflict: Option<bool>,
    pub bridge_us: Option<u64>,
    pub at: Option<u32>,
    pub text_at: Option<u32>,
    #[serde(default, deserialize_with = "answer_class")]
    pub target_class: Option<i8>,
    #[serde(default, deserialize_with = "answer_class")]
    pub draft_class: Option<i8>,
}

fn measured_doubt<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    let value = Option::<f64>::deserialize(d)?;
    if let Some(doubt) = value {
        validate_doubt(doubt).map_err(D::Error::custom)?;
    }
    Ok(value)
}

fn answer_class<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i8>, D::Error> {
    let value = Option::<i8>::deserialize(d)?;
    if value.is_some_and(|class| !(-1..=2).contains(&class)) {
        return Err(D::Error::custom("classe de réponse invalide"));
    }
    Ok(value)
}

#[cfg(feature = "http")]
impl ResolverReport {
    pub(crate) fn from_wire(value: &serde_json::Value) -> Option<Self> {
        let report =
            Self::deserialize(value.get("obrain_resolver").filter(|v| v.is_object())?).ok()?;
        if report.status == ResolverStatus::Certain && report.verdict.is_none() {
            return None;
        }
        Some(report)
    }
}

/// A 307/308 can replay a POST to another host. Use the same prepared request as
/// reqwest, with Fetch's redirect policy set before a claim leaves the browser.
#[cfg(all(feature = "http", target_arch = "wasm32"))]
pub(crate) async fn fetch_without_redirects(
    request: reqwest::Request,
) -> Result<(u16, String), ProviderError> {
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{AbortController, Headers, RequestInit, RequestRedirect, Response};

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(catch, js_name = fetch)]
        async fn fetch(url: &str, init: &RequestInit) -> Result<Response, JsValue>;
    }

    struct AbortOnDrop(AbortController);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    let failed = || ProviderError::Transport("échec de la requête directe avec solveur".into());
    let headers = Headers::new().map_err(|_| failed())?;
    for (name, value) in request.headers() {
        headers
            .append(name.as_str(), value.to_str().map_err(|_| failed())?)
            .map_err(|_| failed())?;
    }
    let body = request
        .body()
        .and_then(|b| b.as_bytes())
        .ok_or_else(failed)?;
    let abort = AbortOnDrop(AbortController::new().map_err(|_| failed())?);
    let init = RequestInit::new();
    init.set_method(request.method().as_str());
    init.set_headers_headers(&headers);
    init.set_body_opt_str(Some(std::str::from_utf8(body).map_err(|_| failed())?));
    init.set_signal(Some(&abort.0.signal()));
    init.set_redirect(RequestRedirect::Error);
    let response = fetch(request.url().as_str(), &init)
        .await
        .map_err(|_| failed())?;
    let text = JsFuture::from(response.text().map_err(|_| failed())?)
        .await
        .map_err(|_| failed())?
        .as_string()
        .ok_or_else(failed)?;
    Ok((response.status(), text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CredentialRef, Preset, ProviderConfig, ProviderId};
    use serde_json::json;

    #[test]
    fn claims_are_bounded_in_bytes_and_redacted_from_debug() {
        let valid =
            json!({"claim":"é".repeat(2048), "mode":"doubt", "min_doubt":0.0, "observe":true});
        let mut request: ResolverRequest = serde_json::from_value(valid.clone()).unwrap();
        request.validate().unwrap();
        assert_eq!(serde_json::to_value(&request).unwrap(), valid);
        assert!(!format!("{request:?}").contains('é'));
        for claim in ["", " \n\t", "abc\0def", &"é".repeat(2049)] {
            request.claim = claim.into();
            assert!(request.validate().is_err());
            assert!(serde_json::from_value::<ResolverRequest>(json!(request)).is_err());
        }
        request.claim = "fait".into();
        for threshold in [-0.01, 1.01, f64::NAN, f64::INFINITY] {
            request.min_doubt = threshold;
            assert!(request.validate().is_err());
            assert!(serde_json::from_value::<ResolverRequest>(json!(request)).is_err());
        }
        let mut extra = valid;
        extra["answers"] = json!(["a", "b", "c"]);
        assert!(serde_json::from_value::<ResolverRequest>(extra).is_err());
    }

    #[test]
    fn reports_allow_only_typed_measurements_and_known_labels() {
        let mut wire = json!({"status":"error","observe":true,"draft_class":-1,
                             "error":"secret","claim":"secret","unexpected":"secret"});
        let report: ResolverReport = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(report.status, ResolverStatus::Error);
        assert!(!serde_json::to_string(&report).unwrap().contains("secret"));
        for (field, invalid) in [
            ("status", json!("pending")),
            ("trigger", json!("secret")),
            ("verdict", json!("secret")),
            ("bridge_us", json!(-1)),
            ("target_class", json!(3)),
            ("draft_class", json!(-2)),
            ("doubt", json!(1.1)),
            ("at", json!(u64::MAX)),
        ] {
            let old = wire[field].clone();
            wire[field] = invalid;
            assert!(
                serde_json::from_value::<ResolverReport>(wire.clone()).is_err(),
                "{field}"
            );
            wire[field] = old;
        }
    }

    #[test]
    fn claims_only_go_to_compatible_literal_loopback_or_oneway() {
        let mut config = ProviderConfig::new(
            ProviderId::new("oneway").unwrap(),
            "Test",
            Preset::OpenAiCompatible,
            CredentialRef::None,
        );
        for base in [
            "http://127.0.0.1:8080/v1",
            "https://[::1]/v1",
            "https://llm.oneway.cloud/v1/",
        ] {
            config.base_url = base.into();
            assert!(config.supports_resolver(), "{base}");
        }
        for base in [
            "http://localhost:8080/v1",
            "http://192.168.0.1/v1",
            "https://127.0.0.1.example/v1",
            "http://llm.oneway.cloud/v1",
            "https://llm.oneway.cloud.example/v1",
            "https://llm.oneway.cloud/v1/other",
            "https://llm.oneway.cloud@example.org/v1",
        ] {
            config.base_url = base.into();
            assert!(!config.supports_resolver(), "{base}");
        }
        config.base_url = "http://127.0.0.1/v1".into();
        config.preset = Preset::LlamaCpp;
        assert!(config.supports_resolver());
        config.base_url = "https://llm.oneway.cloud/v1".into();
        assert!(!config.supports_resolver());
        config.base_url = "http://192.168.0.1/v1".into();
        assert!(!config.supports_resolver());
        config.base_url = "http://127.0.0.1/v1".into();
        config.preset = Preset::Ollama;
        assert!(!config.supports_resolver());
    }
}
