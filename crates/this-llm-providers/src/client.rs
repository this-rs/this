//! One provider, reached over the OpenAI-compatible wire: list its models, fit and
//! budget a conversation, send it (whole or streamed), settle what it really consumed.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use reqwest::RequestBuilder;
use serde_json::{Value, json};
use this_llm::Completion;

use crate::audio::{
    count_audio, estimate_audio_tokens, model_without_audio, provider_without_audio,
    render_openai_audio, without_audio,
};
use crate::budget::{Clock, Ledger, Usage};
use crate::config::{Pricing, ProviderConfig, ProviderId};
use crate::error::ProviderError;
use crate::images::{
    IMAGE_TOKENS_ESTIMATE, count_images, error_message, model_without_vision,
    provider_without_vision, refuses_images, render_openai, without_images,
};
use crate::model::{
    ContextFit, ModelInfo, NextPage, estimate_tokens, fit, next_page, parse_models,
    resolve_capability,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::probe::{MAX_PROBE_CONCURRENCY, ProbeOptions, ProbeVerdict, redact, verdict_of_status};

/// Room the tool question gives a model to think and then call: a reasoning model needs
/// well over 64 tokens before its call (measured: 130 for `nemotron-3-nano-omni`).
#[cfg(not(target_arch = "wasm32"))]
const PROBE_TOOLS_MAX_TOKENS: u32 = 512;
/// A model that answered without calling the tool is asked this many times in all.
#[cfg(not(target_arch = "wasm32"))]
const PROBE_TOOLS_ATTEMPTS: u32 = 2;
use crate::secret::Secret;
use crate::{ConfigError, ResolverReport, ResolverRequest};

/// What the chat template adds around a conversation, estimated once per call.
const TEMPLATE_OVERHEAD_TOKENS: u32 = 8;
const INKLING_CONTEXT: u32 = 1_048_576;

/// Ceiling on the connection phase alone (DNS, TCP, TLS): a reachable engine accepts its
/// socket within seconds, even when it then reads a long prompt for minutes.
#[cfg(not(target_arch = "wasm32"))]
const CONNECT_TIMEOUT_SECS: u64 = 15;

/// One question for a model, as two messages.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    pub system: String,
    pub user: String,
    /// Overrides the provider's `budget.max_output_tokens` for this call.
    pub max_output_tokens: Option<u32>,
    pub temperature: Option<f32>,
}

impl ChatRequest {
    pub fn new(system: impl Into<String>, user: impl Into<String>) -> Self {
        Self {
            system: system.into(),
            user: user.into(),
            max_output_tokens: None,
            temperature: None,
        }
    }
}

/// The answer to a [`ChatRequest`], with what it cost and whether it was cut short.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatResponse {
    pub text: String,
    /// The model the engine ran (resolved, when the configuration left it open).
    pub model: String,
    pub usage: Usage,
    /// The output hit its cap: the text ends mid-thought and must not be trusted as whole.
    pub truncated: bool,
}

/// A conversation in the engine's own message format, with optional tools.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnRequest {
    /// The `messages` array, as the chat endpoint takes it.
    pub messages: Value,
    /// The `tools` array, when the model may call tools.
    pub tools: Option<Value>,
    /// Overrides the provider's `budget.max_output_tokens` for this turn.
    pub max_output_tokens: Option<u32>,
    pub temperature: Option<f32>,
    /// The model of THIS turn, when a router decided one (`Route::model`): it replaces the
    /// provider's configured model, and only for this turn. `None`: the configuration rules.
    pub model: Option<String>,
}

impl TurnRequest {
    pub fn new(messages: Value) -> Self {
        Self {
            messages,
            tools: None,
            max_output_tokens: None,
            temperature: None,
            model: None,
        }
    }

    /// Asks this model for this turn (a routed pair). An empty name means `None`.
    pub fn with_model(mut self, model: Option<&str>) -> Self {
        self.model = model
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_string);
        self
    }

    pub fn with_tools(mut self, tools: Value) -> Self {
        self.tools = Some(tools);
        self
    }
}

/// Why the engine stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finish {
    Stop,
    ToolCalls,
    /// The output hit its cap.
    Length,
    /// Any other reason the engine names, kept verbatim.
    Other(String),
}

impl Finish {
    fn from_reason(reason: &str) -> Self {
        match reason {
            "stop" => Self::Stop,
            "tool_calls" | "function_call" => Self::ToolCalls,
            "length" => Self::Length,
            other => Self::Other(other.to_string()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Stop => "stop",
            Self::ToolCalls => "tool_calls",
            Self::Length => "length",
            Self::Other(reason) => reason,
        }
    }
}

/// The cumulative decoder counters from a llama.cpp streaming response.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DecodeTiming {
    pub tokens: u64,
    pub ms: f64,
}

/// Prompt work reported by the streaming backend, excluding generation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrefillTiming {
    pub cached_tokens: u64,
    pub processed_tokens: u64,
    pub ms: f64,
}

#[cfg(not(target_arch = "wasm32"))]
impl PrefillTiming {
    fn from_wire(value: &Value) -> Option<Self> {
        let timings = value.get("timings")?;
        let ms = timings.get("prompt_ms")?.as_f64()?;
        if !ms.is_finite() || ms < 0.0 {
            return None;
        }
        Some(Self {
            cached_tokens: timings.get("cache_n")?.as_u64()?,
            processed_tokens: timings.get("prompt_n")?.as_u64()?,
            ms,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl DecodeTiming {
    fn from_wire(value: &Value) -> Option<Self> {
        let timings = value.get("timings")?;
        let tokens = timings.get("predicted_n")?.as_u64()?;
        let ms = timings.get("predicted_ms")?.as_f64()?;
        (tokens > 0 && ms.is_finite() && ms > 0.0).then_some(Self { tokens, ms })
    }
}

/// A finished turn: the assistant message in OpenAI shape, and what it cost.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnReply {
    pub content: String,
    /// Tool calls as the engine wrote them (`id`, `type`, `function{name,arguments}`).
    pub tool_calls: Vec<Value>,
    pub finish: Finish,
    /// The model that was ASKED for this turn (the routed or configured one).
    pub model: String,
    /// The model the ENGINE names in its own answer, when it names one. Not the model asked:
    /// that is [`Self::model`]. `None` when the answer names no model: nothing is inferred.
    pub served: Option<String>,
    pub usage: Usage,
    /// True when `usage` is a MEASUREMENT reported by the engine, false when it is the reserved
    /// estimate the client fell back to because the engine reported none or only part. A host that must not
    /// pass an estimate off as a measurement reads this flag, not just `usage`.
    pub usage_measured: bool,
}

/// The model the engine names in its own answer (`model` of the response), when it names one.
/// How many pages of `/models` one listing walks at most. Real catalogues are a few pages;
/// the bound is for an engine whose cursor never ends.
const MAX_MODEL_PAGES: usize = 50;

fn served_of(value: &Value) -> Option<String> {
    value
        .get("model")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

/// A client for one provider. Holds its key; never shows it.
pub struct ProviderClient {
    config: ProviderConfig,
    secret: Option<Secret>,
    http: reqwest::Client,
    ledger: Arc<Mutex<Ledger>>,
    clock: Arc<dyn Clock>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The message of a transport error, with its cause. reqwest's own message stops at
/// "error sending request for url (…)", which hides *why*: a refused connection, an unknown
/// host, a local-network permission. The chain is what a user needs to act on.
fn cause_chain(error: &dyn std::error::Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if !message.contains(&text) {
            message.push_str(" — ");
            message.push_str(&text);
        }
        source = cause.source();
    }
    message
}

fn transport(error: reqwest::Error) -> ProviderError {
    let message = cause_chain(&error);
    if error.is_timeout() {
        ProviderError::Timeout(message)
    } else {
        ProviderError::Transport(message)
    }
}

fn excerpt(text: &str) -> String {
    text.chars().take(300).collect()
}

/// Refuses a turn whose images or sounds the answering model does not read, before it
/// leaves.
///
/// Per MODEL, not per provider: one provider serves models that differ (measured on a
/// llama.cpp relay: two that see, one that hears). `announced` is the catalogue entry of
/// the model that answers, when the turn already had the catalogue in hand; its announced
/// modalities win, yes or no. A model that announced nothing — or a turn that needed no
/// catalogue — falls back on the provider setting (`vision`, `audio`), see
/// [`resolve_capability`]. Unknown on both sides: the medium is sent and the engine
/// answers for itself.
fn refuse_unread_media(
    messages: &Value,
    config: &ProviderConfig,
    model: &str,
    announced: Option<&ModelInfo>,
) -> Result<(), ProviderError> {
    let provider = config.id.as_str();
    let reads = || {
        announced
            .and_then(|entry| entry.input_modalities.as_ref())
            .map(|all| {
                all.iter()
                    .map(|modality| modality.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default()
    };
    let images = count_images(messages);
    if images > 0 {
        let said = announced.and_then(ModelInfo::accepts_images);
        if resolve_capability(said, config.vision) == Some(false) {
            return Err(match said {
                Some(false) => model_without_vision(provider, model, &reads(), images),
                _ => provider_without_vision(provider, images),
            });
        }
    }
    let sounds = count_audio(messages);
    if sounds > 0 {
        let said = announced.and_then(ModelInfo::accepts_audio);
        if resolve_capability(said, config.audio) == Some(false) {
            return Err(match said {
                Some(false) => model_without_audio(provider, model, &reads(), sounds),
                _ => provider_without_audio(provider, sounds),
            });
        }
    }
    Ok(())
}

/// Only llama.cpp's measured counts may leave a private context refusal. A prompt
/// exactly filling the slot also leaves no room for the first output token.
fn measured_overflow(text: &str) -> Option<ProviderError> {
    let body: Value = serde_json::from_str(text).ok()?;
    let error = body.get("error")?.as_object()?;
    if error.get("type")?.as_str()? != "exceed_context_size_error"
        || error
            .get("code")
            .is_some_and(|code| code.as_u64() != Some(400))
    {
        return None;
    }
    let needed = u32::try_from(error.get("n_prompt_tokens")?.as_u64()?).ok()?;
    let window = u32::try_from(error.get("n_ctx")?.as_u64()?).ok()?;
    (window > 0 && needed >= window)
        .then_some(ProviderError::ExactContextOverflow { needed, window })
}

/// Classify a non-2xx answer without exposing any provider text on a resolver turn.
fn status_error(code: u16, text: &str, images: usize, private: bool) -> ProviderError {
    // Providers sometimes echo the request body verbatim on failure, including a claim.
    if private
        && code == 400
        && let Some(overflow) = measured_overflow(text)
    {
        return overflow;
    }
    if images > 0 && refuses_images(text) {
        return ProviderError::ImagesUnsupported {
            code,
            detail: if private {
                "images non prises en charge".into()
            } else {
                excerpt(&error_message(text))
            },
        };
    }
    ProviderError::Status {
        code,
        excerpt: if private {
            "requête avec solveur refusée".into()
        } else {
            excerpt(text)
        },
    }
}

fn parse_json(code: u16, text: &str, images: usize, private: bool) -> Result<Value, ProviderError> {
    if !(200..300).contains(&code) {
        return Err(status_error(code, text, images, private));
    }
    serde_json::from_str(text).map_err(|error| {
        if private {
            ProviderError::Parse("JSON invalide en réponse au solveur".into())
        } else {
            ProviderError::Parse(format!("JSON invalide : {error} ({})", excerpt(text)))
        }
    })
}

/// Reads an answer: a non-2xx status becomes an error (see [`status_error`]). `images` is
/// how many images the request carried.
async fn read_json(
    response: reqwest::Response,
    images: usize,
    private: bool,
) -> Result<Value, ProviderError> {
    let status = response.status();
    let text = response.text().await.map_err(transport)?;
    parse_json(status.as_u16(), &text, images, private)
}

async fn send_generation(
    request: RequestBuilder,
    images: usize,
    resolver: bool,
) -> Result<Value, ProviderError> {
    #[cfg(target_arch = "wasm32")]
    if resolver {
        let (code, text) =
            crate::resolver::fetch_without_redirects(request.build().map_err(transport)?).await?;
        return parse_json(code, &text, images, true);
    }
    read_json(request.send().await.map_err(transport)?, images, resolver).await
}

// Partial usage objects can inform accounting but cannot turn estimates or
// invented zeroes into a measurement at the public harness boundary.
fn has_measured_usage(usage: Option<&Value>) -> bool {
    usage.is_some_and(|usage| {
        usage.get("prompt_tokens").and_then(Value::as_u64).is_some()
            && usage
                .get("completion_tokens")
                .and_then(Value::as_u64)
                .is_some()
    })
}

/// The usage an engine reports, priced; or the reserved estimate when it reports none.
fn usage_of(value: &Value, fallback: Usage, pricing: Option<Pricing>) -> Usage {
    let Some(reported) = value.get("usage").filter(|usage| !usage.is_null()) else {
        // An engine that reports no usage is charged what was reserved: the safe side.
        return fallback;
    };
    let input = reported
        .get("prompt_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(fallback.input_tokens);
    let output = reported
        .get("completion_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Usage {
        input_tokens: input,
        output_tokens: output,
        cost_micros: pricing.map_or(0, |price| price.cost_micros(input, output)),
    }
}

/// A reservation on the ledger. Settled by [`Reservation::settle`]; anything else that
/// drops it (an error, an abandoned stream) gives the reserved amount back.
struct Reservation {
    ledger: Arc<Mutex<Ledger>>,
    id: ProviderId,
    day: u64,
    reserved: Usage,
    settled: bool,
}

impl Reservation {
    fn settle(mut self, actual: Usage) {
        lock(&self.ledger).settle(&self.id, self.day, self.reserved, actual);
        self.settled = true;
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if !self.settled {
            lock(&self.ledger).release(&self.id, self.day, self.reserved);
        }
    }
}

impl ProviderClient {
    pub(crate) fn new(
        config: ProviderConfig,
        secret: Option<Secret>,
        ledger: Arc<Mutex<Ledger>>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, ProviderError> {
        // On a native target the client carries the configured timeout. In a browser
        // the page's own network stack decides, and reqwest offers no timeout there.
        //
        // `timeout_secs` is a SILENCE limit, never a total deadline. `ClientBuilder::timeout`
        // bounds the whole exchange, streamed body included: a local engine that reads a long
        // prompt then writes 4096 tokens (measured 07/11/2026: 53 tok/s, so 77 s for the
        // output alone) was cut at 120 s while it was still talking. A read timeout resets on
        // every chunk: a live stream runs as long as it needs, a mute one stops after
        // `timeout_secs`.
        let builder = reqwest::Client::builder();
        #[cfg(not(target_arch = "wasm32"))]
        let builder = {
            let silence = std::time::Duration::from_secs(config.timeout_secs);
            builder
                .connect_timeout(silence.min(std::time::Duration::from_secs(CONNECT_TIMEOUT_SECS)))
                .read_timeout(silence)
        };
        // `http` + secret : la validation a exigé une IP loopback LITTÉRALE. Un proxy
        // d'environnement ou une redirection pourrait quand même emmener le Bearer ailleurs.
        // Les routes OpenAI-compatibles sur IP privée en HTTP sans clé doivent aussi parler
        // directement à l'hôte, pour que le catalogue et le compte Inkling viennent du même moteur.
        //
        // Natif seulement : en wasm, `reqwest` n'expose ni `no_proxy` ni `redirect` (le navigateur
        // décide), et c'est pourquoi `ProviderConfig::validate` y refuse TOUJOURS `http` + credential
        // — ce chemin n'y est donc jamais atteint avec un secret.
        #[cfg(not(target_arch = "wasm32"))]
        let builder = if config.literal_loopback()
            || config.literal_private_http_without_credential()
            || (config.base_url.starts_with("http://") && secret.is_some())
        {
            builder
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
        } else if matches!(config.credential, this_llm::CredentialRef::Session(_))
            || config.supports_resolver()
        {
            // Une redirection ne doit transmettre ni preuve de compte ni affirmation ailleurs.
            builder.redirect(reqwest::redirect::Policy::none())
        } else {
            builder
        };
        let http = builder
            .build()
            .map_err(|error| ProviderError::Transport(format!("client HTTP : {error}")))?;
        Ok(Self {
            config,
            secret,
            http,
            ledger,
            clock,
        })
    }

    pub fn config(&self) -> &ProviderConfig {
        &self.config
    }

    pub fn id(&self) -> &ProviderId {
        &self.config.id
    }

    /// For a settings screen: label, host and model. Never the key, never the full URL.
    pub fn describe(&self) -> String {
        let host = self
            .config
            .base_url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or_default();
        let model = self.config.model.as_deref().unwrap_or("(modèle annoncé)");
        format!("{} · {host} · {model}", self.config.label)
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.config.normalized_base_url())
    }

    fn authorize(&self, request: RequestBuilder) -> RequestBuilder {
        match &self.secret {
            Some(secret) => request.bearer_auth(secret.expose()),
            None => request,
        }
    }

    /// Appel brut vers la RACINE du moteur (`/props`, `/slots/N?action=save`…), avec le même
    /// secret que les tours et sans le suffixe `/v1`. Sert aux opérations de cache de préfixe,
    /// qui ne sont pas des tours. Renvoie le statut HTTP et le corps JSON (`Null` si absent ou
    /// illisible). Un échec de transport est une erreur ; un statut d'erreur ne l'est pas : c'est
    /// à l'appelant de le lire.
    pub async fn engine_call(
        &self,
        method: reqwest::Method,
        chemin: &str,
        corps: Option<Value>,
        delai: std::time::Duration,
    ) -> Result<(u16, Value), String> {
        let base = self.config.normalized_base_url();
        let racine = base.strip_suffix("/v1").unwrap_or(base);
        let mut requete = self
            .authorize(self.http.request(method, format!("{racine}/{chemin}")))
            .timeout(delai);
        if let Some(corps) = corps {
            requete = requete.json(&corps);
        }
        let reponse = requete.send().await.map_err(|erreur| erreur.to_string())?;
        let statut = reponse.status().as_u16();
        let texte = reponse.text().await.map_err(|erreur| erreur.to_string())?;
        Ok((statut, serde_json::from_str(&texte).unwrap_or(Value::Null)))
    }

    /// The models the engine announces, ALL pages of them. Fails when the engine does not
    /// answer; a later page that fails fails the whole list, because a partial catalogue
    /// reads as a complete one.
    ///
    /// Three guards keep the walk finite and safe: at most [`MAX_MODEL_PAGES`] pages; a page
    /// that adds no new id, or that repeats the cursor just used, ends it (an engine that
    /// ignores the cursor would otherwise answer the same page every time); and a `next` link
    /// is followed only on the engine's own origin — the key must not go anywhere else.
    pub async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let mut models: Vec<ModelInfo> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut next: Option<NextPage> = None;
        for _ in 0..MAX_MODEL_PAGES {
            let request = match &next {
                None => self.http.get(self.url("models")),
                Some(NextPage::Cursor { param, value }) => {
                    let mut url = reqwest::Url::parse(&self.url("models")).map_err(|error| {
                        ProviderError::Parse(format!("adresse du catalogue invalide : {error}"))
                    })?;
                    url.query_pairs_mut().append_pair(param, value);
                    self.http.get(url)
                }
                Some(NextPage::Link(link)) => self.http.get(link),
            };
            let response = self.authorize(request).send().await.map_err(transport)?;
            let body = read_json(response, 0, false).await?;
            let before = models.len();
            for model in parse_models(&body)? {
                if seen.insert(model.id.clone()) {
                    models.push(model);
                }
            }
            let following = next_page(&body);
            let progressed = models.len() > before;
            match following {
                Some(page)
                    if progressed && Some(&page) != next.as_ref() && self.may_follow(&page) =>
                {
                    next = Some(page);
                }
                _ => break,
            }
        }
        Ok(models)
    }

    /// A cursor goes back to the same endpoint; a link only if it stays on the engine's origin.
    fn may_follow(&self, page: &NextPage) -> bool {
        match page {
            NextPage::Cursor { .. } => true,
            NextPage::Link(link) => {
                match (
                    reqwest::Url::parse(link),
                    reqwest::Url::parse(self.config.normalized_base_url()),
                ) {
                    (Ok(link), Ok(base)) => link.origin() == base.origin(),
                    _ => false,
                }
            }
        }
    }

    /// `/models`, bounded by the OPENING delay. Here the catalogue only serves the window of
    /// a configured model (or the choice among the checked ones): it is asked at every turn,
    /// and a catalogue that hangs must not hold the turn for the whole silence delay
    /// (`timeout_secs`, 120 s by default) before the turn has even opened.
    ///
    /// In a page (wasm32) there is no timer here: the browser's fetch is the only bound, as
    /// it already was. That path is the development one, not the target.
    async fn announced_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let open = self.config.open_timeout();
            match tokio::time::timeout(open, self.list_models()).await {
                Ok(result) => result,
                Err(_) => Err(ProviderError::Timeout(format!(
                    "{} : le catalogue (/models) n'a pas répondu en {} s",
                    self.config.label,
                    open.as_secs()
                ))),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.list_models().await
        }
    }

    /// The model to ask and the window it has, resolved from the turn's own choice (a routed
    /// pair), else the configuration, and the engine's announcement. An engine without
    /// `/models` is still usable when a model is named: the window then comes from the
    /// configuration, or stays unknown.
    ///
    /// The last element is the catalogue entry of that model, when the catalogue was asked
    /// FOR THE WINDOW and holds it: its announced modalities then decide what may be sent
    /// (see [`refuse_unread_media`]). It is never asked for that purpose alone — a path
    /// that needs no `/models` round trip returns `None`, and the provider setting decides.
    async fn resolve_model(
        &self,
        wanted: Option<&str>,
        require_active_inkling: bool,
    ) -> Result<(String, Option<u32>, Option<u32>, Option<ModelInfo>), ProviderError> {
        let named = wanted
            .map(str::to_string)
            .or_else(|| self.config.model.clone());
        if let Some(name) = &named
            && self.config.supports_verified_inkling_slot(name)
        {
            let models = match self.announced_models().await {
                Ok(models) => models,
                Err(error) if require_active_inkling => return Err(error),
                Err(_) => Vec::new(),
            };
            let model = models.iter().find(|model| model.id == *name);
            if let Some(active) = model.and_then(|model| model.active_context_window) {
                let window = self.config.context_window.unwrap_or(active).min(active);
                return Ok((name.clone(), Some(window), Some(active), model.cloned()));
            }
            // An older local endpoint can still serve the standard protocol, but
            // an advertised training limit alone cannot activate the long path.
            let window = self
                .config
                .context_window
                .filter(|n| *n < INKLING_CONTEXT)
                .or_else(|| {
                    model
                        .and_then(|model| model.context_window)
                        .filter(|n| *n < INKLING_CONTEXT)
                });
            if !require_active_inkling {
                return Ok((name.clone(), window, None, model.cloned()));
            }
        }
        if require_active_inkling {
            return Err(ProviderError::Parse(
                "Le moteur local Inkling et son slot ne sont plus confirmés".into(),
            ));
        }
        // A named model with a configured window needs nothing from the engine: no `/models`
        // round trip per turn, and no exposure to a catalogue that is slow or down.
        if let (Some(name), Some(window)) = (&named, self.config.context_window) {
            return Ok((name.clone(), Some(window), None, None));
        }
        let (model, announced, entry) = match (&named, self.announced_models().await) {
            (Some(name), Ok(models)) => {
                // An engine that serves ONE model (llama-server) answers whatever name it is
                // given: a configured name that differs from its file name still gets that
                // model's window, instead of no window (and no fitting of the output cap).
                // The same entry speaks for what that model reads.
                let entry = models
                    .iter()
                    .find(|model| &model.id == name)
                    .or(match models.as_slice() {
                        [only] => Some(only),
                        _ => None,
                    })
                    .cloned();
                let window = entry.as_ref().and_then(|model| model.context_window);
                (name.clone(), window, entry)
            }
            (Some(name), Err(_)) => (name.clone(), None, None),
            (None, Ok(models)) => {
                // La liste cochée est un ORDRE de préférence, pas un filtre : le premier
                // coché que le moteur annonce gagne, sinon le premier qu'il annonce. Un
                // modèle coché puis retiré du catalogue ne bloque donc rien.
                let choisi = self
                    .config
                    .models
                    .iter()
                    .find_map(|voulu| models.iter().find(|model| &model.id == voulu))
                    .or_else(|| models.first())
                    .ok_or_else(|| ProviderError::NoModel(self.config.id.to_string()))?;
                (
                    choisi.id.clone(),
                    choisi.context_window,
                    Some(choisi.clone()),
                )
            }
            // Un moteur qui cache sa liste (`/models` en erreur) mais sert un modèle coché
            // reste utilisable : la fenêtre est inconnue, le plafond n'est pas rétréci.
            (None, Err(error)) => match self.config.models.first() {
                Some(premier) => (premier.clone(), None, None),
                None => return Err(error),
            },
        };
        Ok((model, self.config.context_window.or(announced), None, entry))
    }

    /// Fits, reserves, and says which model answers. The reservation is returned, not
    /// held: whoever sends the request owns it, and dropping it gives the budget back.
    ///
    /// Also renders the messages in the engine's dialect (images included): a request
    /// whose images cannot go is refused here, before any network call.
    async fn prepare(
        &self,
        request: &TurnRequest,
        stream: bool,
        require_active_inkling: bool,
        resolver: Option<&ResolverRequest>,
    ) -> Result<(String, Reservation, Value), ProviderError> {
        if let Some(resolver) = resolver {
            resolver.validate()?;
            if !self.config.supports_resolver() {
                return Err(ConfigError::Resolver(
                    "le solveur exige un moteur compatible sur une IP loopback ou OneWay",
                )
                .into());
            }
        }
        // The FORM is checked here, before any network call: an image still a `ref`, a
        // wrong type, a medium on a non-user message. Whether the medium may go AT ALL is
        // not asked yet (`None`): that answer belongs to the model, known only below.
        let messages = render_openai(&request.messages, self.config.id.as_str(), None)?;
        // L'audio se rend APRÈS les images, sur un `content` qui peut déjà être un
        // tableau : les deux médias cohabitent, aucun n'écrase l'autre. Refusé ici,
        // avant tout appel réseau, quand un son n'est pas résolu ou quand son type
        // n'est pas `audio/*`.
        let messages = render_openai_audio(&messages, self.config.id.as_str(), None)?;
        let (model, window, inkling_slot, announced) = self
            .resolve_model(request.model.as_deref(), require_active_inkling)
            .await?;
        // Still before the turn leaves: the model's own announcement first, the provider
        // setting when the model said nothing.
        refuse_unread_media(&request.messages, &self.config, &model, announced.as_ref())?;
        if require_active_inkling && !window.is_some_and(|window| window >= INKLING_CONTEXT) {
            return Err(ProviderError::Context {
                needed: INKLING_CONTEXT,
                window: window.unwrap_or_default(),
            });
        }

        let images = count_images(&request.messages);
        let ceiling = request
            .max_output_tokens
            .unwrap_or(self.config.budget.max_output_tokens);
        let mut body = self.body(&model, messages, request, ceiling, stream);
        if inkling_slot.is_some() {
            body["cache_prompt"] = json!(true);
            if stream {
                body["stream_options"] = json!({"include_usage": true});
                body["return_progress"] = json!(true);
            }
        }
        // The ordinary protocol also works with engines that advertise a large slot
        // and have no endpoint for exact token counts.
        let input = if require_active_inkling {
            // Count the exact chat template, including tools, with the running
            // engine. This route tokenizes only and does not schedule inference.
            let response = self
                .authorize(
                    self.http
                        .post(self.url("chat/completions/input_tokens"))
                        .json(&body),
                )
                .send()
                .await
                .map_err(transport)?;
            let count = read_json(response, images, false).await?;
            count["input_tokens"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| {
                    ProviderError::Parse("Inkling : mesure exacte du contexte absente".into())
                })?
        } else {
            // A flat estimate avoids counting the base64 characters of every image.
            let images = u32::try_from(images).unwrap_or(u32::MAX);
            let mut payload = without_audio(&without_images(&request.messages)).to_string();
            if let Some(tools) = &request.tools {
                payload.push_str(&tools.to_string());
            }
            estimate_tokens(&payload)
                .saturating_add(TEMPLATE_OVERHEAD_TOKENS)
                .saturating_add(images.saturating_mul(IMAGE_TOKENS_ESTIMATE))
                // Un son se compte par sa DURÉE, jamais par ses octets (voir
                // `crate::audio`) : une note de dix secondes pèse des mégaoctets
                // de base64 et quelques centaines de jetons.
                .saturating_add(estimate_audio_tokens(&request.messages))
        };

        // An explicit output cap is kept or refused. The default cap is only a ceiling:
        // it shrinks to the room the window leaves after the input, so a small window
        // still answers. A cut-off answer is flagged by `truncated`, never hidden.
        let max_output = match (request.max_output_tokens, window) {
            (Some(explicit), _) => explicit,
            (None, Some(window)) => self
                .config
                .budget
                .max_output_tokens
                .min(window.saturating_sub(input)),
            (None, None) => self.config.budget.max_output_tokens,
        };
        if let Some(window) = window {
            let needed = input.saturating_add(max_output);
            if input >= window
                || matches!(fit(input, max_output, window), ContextFit::TooLong { .. })
            {
                return Err(if require_active_inkling {
                    ProviderError::ExactContextOverflow { needed, window }
                } else {
                    ProviderError::Context { needed, window }
                });
            }
        }

        let reservation = self.reserve_turn(input, max_output)?;
        body["max_tokens"] = json!(max_output);
        // The claim belongs only to generation, never to the /input_tokens request.
        if let Some(resolver) = resolver {
            body["obrain_resolver"] = json!(resolver);
        }
        Ok((model, reservation, body))
    }

    fn reserve_turn(&self, input: u32, max_output: u32) -> Result<Reservation, ProviderError> {
        let estimate = Usage {
            input_tokens: u64::from(input),
            output_tokens: u64::from(max_output),
            cost_micros: self.config.pricing.map_or(0, |price| {
                price.cost_micros(u64::from(input), u64::from(max_output))
            }),
        };
        let day = self.clock.day();
        // The guard is dropped at the end of the statement: no lock is held across an await.
        lock(&self.ledger).reserve(&self.config, day, estimate)?;
        let reservation = Reservation {
            ledger: Arc::clone(&self.ledger),
            id: self.config.id.clone(),
            day,
            reserved: estimate,
            settled: false,
        };
        Ok(reservation)
    }

    /// The JSON body for one request. `messages` are the ones [`Self::prepare`] rendered.
    /// `stream` asks for server-sent events and the usage of the stream, which
    /// OpenAI-compatible engines send as a final chunk.
    fn body(
        &self,
        model: &str,
        messages: Value,
        request: &TurnRequest,
        max_output: u32,
        stream: bool,
    ) -> Value {
        let mut body = json!({
            "model": model,
            "messages": messages,
            "max_tokens": max_output,
        });
        // La température n'est envoyée QUE si l'appelant la fixe. Certains moteurs
        // (SubQ) imposent `temperature = 1` et refusent toute autre valeur ; omise,
        // l'API applique son défaut au lieu d'un 400.
        if let Some(t) = request.temperature {
            body["temperature"] = json!(t);
        }
        if let Some(tools) = &request.tools {
            body["tools"] = tools.clone();
            body["tool_choice"] = json!("auto");
        }
        if stream {
            body["stream"] = json!(true);
            // Pas de `stream_options` : c'est un champ optionnel (l'usage en fin de flux)
            // que plusieurs endpoints OpenAI-compat REFUSENT — NVIDIA NIM le rejette, ce qui
            // faisait échouer le CHAT alors que `/v1/models` marchait (cf. bug « Crush envoie
            // un paramètre non supporté à NIM »). On perd l'usage du stream, on garde la
            // compatibilité.
        }
        // On n'envoie `enable_thinking` que pour ACTIVER la réflexion. L'envoyer à
        // `false` casse les moteurs qui ne peuvent pas la désactiver (SubQ : « Thinking
        // cannot be disabled for this model »). Par défaut (thinking = false) on
        // n'envoie rien — le moteur applique son propre défaut.
        if self.config.preset.is_local() && self.config.thinking {
            body["chat_template_kwargs"] = json!({ "enable_thinking": true });
        }
        body
    }

    /// Asks one question and waits for the whole answer.
    pub async fn chat(&self, request: ChatRequest) -> Result<ChatResponse, ProviderError> {
        let turn = TurnRequest {
            messages: json!([
                { "role": "system", "content": request.system },
                { "role": "user", "content": request.user },
            ]),
            tools: None,
            max_output_tokens: request.max_output_tokens,
            temperature: request.temperature,
            model: None,
        };
        let reply = self.send_turn(turn).await?;
        Ok(ChatResponse {
            text: reply.content,
            model: reply.model,
            usage: reply.usage,
            truncated: reply.finish == Finish::Length,
        })
    }

    /// Sends a conversation (and its tools) and waits for the whole assistant message.
    pub async fn send_turn(&self, request: TurnRequest) -> Result<TurnReply, ProviderError> {
        self.send_turn_with_resolver(request, None)
            .await
            .map(|(reply, _)| reply)
    }

    /// Sends one turn and returns only the report explicitly requested for it, if available.
    pub async fn send_turn_with_resolver(
        &self,
        request: TurnRequest,
        resolver: Option<&ResolverRequest>,
    ) -> Result<(TurnReply, Option<ResolverReport>), ProviderError> {
        let (model, reservation, body) = self.prepare(&request, false, false, resolver).await?;
        // Any error below drops the reservation, which gives the budget back.
        let value = send_generation(
            self.authorize(self.http.post(self.url("chat/completions")).json(&body)),
            count_images(&request.messages),
            resolver.is_some(),
        )
        .await?;

        let message = value.pointer("/choices/0/message");
        let content = message
            .and_then(|message| message.get("content"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let tool_calls = message
            .and_then(|message| message.get("tool_calls"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if message.is_none() {
            if resolver.is_some() {
                return Err(ProviderError::Parse("réponse sans message".into()));
            }
            return Err(ProviderError::Parse(format!(
                "réponse sans message : {}",
                excerpt(&value.to_string())
            )));
        }
        let finish = match value
            .pointer("/choices/0/finish_reason")
            .and_then(Value::as_str)
        {
            Some(reason) => Finish::from_reason(reason),
            None if !tool_calls.is_empty() => Finish::ToolCalls,
            None => Finish::Stop,
        };
        let usage_measured = has_measured_usage(value.get("usage"));
        let usage = usage_of(&value, reservation.reserved, self.config.pricing);
        let served = served_of(&value);

        let reply = TurnReply {
            content,
            tool_calls,
            finish,
            model,
            served,
            usage,
            usage_measured,
        };
        reservation.settle(usage);
        Ok((
            reply,
            resolver.and_then(|_| ResolverReport::from_wire(&value)),
        ))
    }

    /// Sends a conversation and returns a [`Turn`] that yields the text as it arrives.
    ///
    /// Dropping the turn before it ends closes the connection and gives the reserved
    /// budget back. The host owns the loop, the silence timeout and the cancellation.
    /// Native targets only: a browser answers in one piece, through [`Self::send_turn`].
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_turn(&self, request: TurnRequest) -> Result<Turn, ProviderError> {
        self.open_turn_with_context_validation(request, false).await
    }

    /// When exact admission is required, reject the turn before generation if
    /// the current provider no longer serves the verified Inkling slot.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_turn_with_context_validation(
        &self,
        request: TurnRequest,
        require_active_inkling: bool,
    ) -> Result<Turn, ProviderError> {
        self.open_turn_with_decode_timing(request, require_active_inkling, false)
            .await
    }

    /// Requests llama.cpp per-token decode counters for a compatible loopback engine.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_turn_with_decode_timing(
        &self,
        request: TurnRequest,
        require_active_inkling: bool,
        enable_timings: bool,
    ) -> Result<Turn, ProviderError> {
        self.open_turn_with_resolver(request, require_active_inkling, enable_timings, None)
            .await
    }

    /// Streams one turn with an optional claim. Read the report through [`Turn::resolver_report`].
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_turn_with_resolver(
        &self,
        request: TurnRequest,
        require_active_inkling: bool,
        enable_timings: bool,
        resolver: Option<&ResolverRequest>,
    ) -> Result<Turn, ProviderError> {
        let started = std::time::Instant::now();
        let (model, reservation, mut body) = self
            .prepare(&request, true, require_active_inkling, resolver)
            .await?;
        let timings_requested = enable_timings
            && self.config.preset == this_llm::Preset::OpenAiCompatible
            && self.config.literal_loopback();
        if timings_requested {
            body["timings_per_token"] = json!(true);
        }
        // The headers of a streamed answer arrive within seconds on a healthy engine. A model
        // that is listed but not served accepts the request and never opens: bounded here, by
        // the OPENING delay, while `read_timeout` (the silence delay) keeps guarding a stream
        // that has begun.
        let open = self.config.open_timeout();
        let never_opened = || {
            ProviderError::Timeout(format!(
                "{} · {model} : aucune réponse à l'ouverture en {} s",
                self.config.label,
                open.as_secs()
            ))
        };
        let deadline = tokio::time::Instant::now() + open;
        let response = loop {
            let sending = self
                .authorize(self.http.post(self.url("chat/completions")).json(&body))
                .send();
            let response = match tokio::time::timeout_at(deadline, sending).await {
                Ok(Ok(response)) => response,
                Ok(Err(error)) if error.is_timeout() => return Err(never_opened()),
                Ok(Err(error)) => return Err(transport(error)),
                Err(_) => return Err(never_opened()),
            };
            if response.status().is_success() {
                break response;
            }
            let code = response.status().as_u16();
            let text = response.text().await.unwrap_or_default();
            let error = status_error(
                code,
                &text,
                count_images(&request.messages),
                resolver.is_some(),
            );
            // A measured refusal can echo the entire request, including timings_per_token.
            // Retrying the same prompt would discard the counts needed to shorten it.
            if !matches!(error, ProviderError::ExactContextOverflow { .. })
                && matches!(code, 400 | 422)
                && body.get("timings_per_token").is_some()
                && text.contains("timings_per_token")
            {
                body.as_object_mut()
                    .expect("chat body")
                    .remove("timings_per_token");
                continue;
            }
            return Err(error);
        };
        Ok(self.start_stream(response, started, model, reservation, resolver.is_some()))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start_stream(
        &self,
        response: reqwest::Response,
        started: std::time::Instant,
        model: String,
        reservation: Reservation,
        resolver_requested: bool,
    ) -> Turn {
        Turn {
            response,
            started,
            first_generated: None,
            decode_timing: None,
            resolver_requested,
            resolver_report: None,
            prefill_timing: None,
            pending: Vec::new(),
            content: String::new(),
            reasoning: String::new(),
            calls: Vec::new(),
            finish: None,
            done_seen: false,
            ended: false,
            alive: false,
            progress: false,
            last_was_progress: false,
            last_progress: std::time::Instant::now(),
            no_progress: Turn::NO_PROGRESS_LIMIT,
            reported: None,
            served: None,
            model,
            pricing: self.config.pricing,
            reservation,
        }
    }
}

/// A probe in flight (`Send`: a host runs the whole batch on a multi-threaded runtime), polled by [`ProviderClient::probe_all_with`].
#[cfg(not(target_arch = "wasm32"))]
type Probing<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = ProbeVerdict> + Send + 'a>>;

#[cfg(not(target_arch = "wasm32"))]
impl ProviderClient {
    /// Sends ONE minimal message to `model` and says what became of it. Never fails: every
    /// outcome, a refused key and an unplugged engine included, is a [`ProbeVerdict`].
    ///
    /// Waits [`crate::DEFAULT_PROBE_TIMEOUT`] (10 s) for an answer. `with_tools` adds a second
    /// request, with a tool on offer, to learn whether the model calls tools.
    ///
    /// A probe does not go through the budget: it is not a turn, it reserves nothing and
    /// settles nothing, so asking about 84 models does not eat the day's ceiling. It is not
    /// free for the engine all the same (one request, or two with tools, per model): a host
    /// runs it on demand, never in the background. The verdict's text never holds the key.
    pub async fn probe(&self, model: &str, with_tools: bool) -> ProbeVerdict {
        self.probe_with(model, &ProbeOptions::default().with_tools(with_tools))
            .await
    }

    /// [`Self::probe`] with its options (the delay, notably).
    pub async fn probe_with(&self, model: &str, options: &ProbeOptions) -> ProbeVerdict {
        let plain = json!({
            "model": model,
            "messages": [{ "role": "user", "content": "Réponds seulement : ok" }],
            "max_tokens": 16,
        });
        let started = std::time::Instant::now();
        if let Err(verdict) = self.probe_request(&plain, options).await {
            return verdict;
        }
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let tools = if options.with_tools {
            self.probe_tools(model, options).await
        } else {
            None
        };
        ProbeVerdict::Answers { ms, tools }
    }

    /// Whether the model calls the tool it is offered. `None` when the question could not be
    /// settled: the model did answer, so that is not a failure, but it says nothing about
    /// tools (mute, unreachable, or an answer cut by the limit before the model chose).
    ///
    /// Measured on NVIDIA NIM (11/11/2026): a reasoning model spends its first tokens thinking,
    /// so with `max_tokens` 64 it stops with `finish_reason: length` BEFORE the tool call
    /// (`nemotron-3-nano-omni`: 64 tokens used, no call; 256 tokens: call). A cut answer is not
    /// "no tools". And one sample can miss (`diffusiongemma` once answered in plain text), so a
    /// model that answered WITHOUT calling the tool is asked a second time before the verdict
    /// is `Some(false)`.
    async fn probe_tools(&self, model: &str, options: &ProbeOptions) -> Option<bool> {
        let body = json!({
            "model": model,
            "messages": [{ "role": "user",
                "content": "Lis le module « courses » avec ton outil." }],
            "max_tokens": PROBE_TOOLS_MAX_TOKENS,
            "tools": [{
                "type": "function",
                "function": {
                    "name": "lire_module",
                    "description": "Lit un module installé par son nom.",
                    "parameters": {
                        "type": "object",
                        "properties": { "nom": { "type": "string", "description": "nom du module" } },
                        "required": ["nom"],
                    },
                },
            }],
            "tool_choice": "auto",
        });
        for _attempt in 0..PROBE_TOOLS_ATTEMPTS {
            match self.probe_request(&body, options).await {
                Ok(value) => {
                    if value
                        .pointer("/choices/0/message/tool_calls")
                        .and_then(Value::as_array)
                        .is_some_and(|calls| !calls.is_empty())
                    {
                        return Some(true);
                    }
                    // Cut by the limit: the model had not finished choosing. Not an answer.
                    if value
                        .pointer("/choices/0/finish_reason")
                        .and_then(Value::as_str)
                        == Some("length")
                    {
                        return None;
                    }
                    // Answered in words, no call: ask once more before concluding.
                }
                // An engine that refuses the tools field (400) says the model has none.
                Err(ProbeVerdict::Refused {
                    reason: crate::probe::Refusal::Other,
                    ..
                }) => return Some(false),
                Err(_) => return None,
            }
        }
        Some(false)
    }

    /// One non-streamed request under the probe delay: the JSON on a 200, the verdict otherwise.
    async fn probe_request(
        &self,
        body: &Value,
        options: &ProbeOptions,
    ) -> Result<Value, ProbeVerdict> {
        let started = std::time::Instant::now();
        let after_ms = || u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let secret = self.secret.as_ref().map(Secret::expose);
        let unreachable = |error: &reqwest::Error| ProbeVerdict::Unreachable {
            detail: redact(&cause_chain(error), secret),
        };
        let sent = self
            .authorize(
                self.http
                    .post(self.url("chat/completions"))
                    .timeout(options.timeout)
                    .json(body),
            )
            .send()
            .await;
        let response = match sent {
            Ok(response) => response,
            Err(error) if error.is_timeout() => {
                return Err(ProbeVerdict::Mute {
                    after_ms: after_ms(),
                });
            }
            Err(error) => return Err(unreachable(&error)),
        };
        let status = response.status();
        let text = match response.text().await {
            Ok(text) => text,
            Err(error) if error.is_timeout() => {
                return Err(ProbeVerdict::Mute {
                    after_ms: after_ms(),
                });
            }
            Err(error) => return Err(unreachable(&error)),
        };
        if !status.is_success() {
            return Err(verdict_of_status(status.as_u16(), &text, secret));
        }
        // A 200 is an answer; a body that does not read is still one (`Null`).
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// Probes every model, at most `concurrency` at a time (never more than
    /// [`MAX_PROBE_CONCURRENCY`], never fewer than one), and returns the verdicts in the
    /// order of `models`. Dropping the future abandons every probe still in flight.
    pub async fn probe_all(
        &self,
        models: &[String],
        with_tools: bool,
        concurrency: usize,
    ) -> Vec<ProbeVerdict> {
        self.probe_all_with(
            models,
            &ProbeOptions::default().with_tools(with_tools),
            concurrency,
        )
        .await
    }

    /// [`Self::probe_all`] with its options.
    pub async fn probe_all_with(
        &self,
        models: &[String],
        options: &ProbeOptions,
        concurrency: usize,
    ) -> Vec<ProbeVerdict> {
        use std::task::Poll;

        let limit = concurrency.clamp(1, MAX_PROBE_CONCURRENCY);
        let mut verdicts: Vec<Option<ProbeVerdict>> = vec![None; models.len()];
        let mut next = 0;
        // No spawn, no extra crate: the probes are polled together from this one future,
        // so dropping it drops them (and closes their sockets).
        let mut running: Vec<(usize, Probing<'_>)> = Vec::new();
        std::future::poll_fn(|cx| {
            loop {
                while running.len() < limit && next < models.len() {
                    let model = models[next].as_str();
                    running.push((next, Box::pin(self.probe_with(model, options))));
                    next += 1;
                }
                if running.is_empty() {
                    return Poll::Ready(());
                }
                let mut finished = false;
                let mut slot = 0;
                while slot < running.len() {
                    if let Poll::Ready(verdict) = running[slot].1.as_mut().poll(cx) {
                        let (index, _) = running.swap_remove(slot);
                        verdicts[index] = Some(verdict);
                        finished = true;
                    } else {
                        slot += 1;
                    }
                }
                if !finished {
                    return Poll::Pending;
                }
            }
        })
        .await;
        verdicts
            .into_iter()
            .map(|verdict| {
                verdict.unwrap_or(ProbeVerdict::Unreachable {
                    detail: String::new(),
                })
            })
            .collect()
    }
}

/// A tool call still being written by the engine: see [`Turn::tool_drafts`].
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDraft {
    /// The position of the call in the reply.
    pub index: usize,
    /// The tool named so far; empty until the engine has sent the name.
    pub name: String,
    /// How many bytes of arguments have arrived.
    pub argument_bytes: usize,
}

/// One streamed turn. Yields the text pieces as they arrive; [`Turn::complete`] settles
/// the budget once the stream has ended. Native targets only.
#[cfg(not(target_arch = "wasm32"))]
pub struct Turn {
    response: reqwest::Response,
    started: std::time::Instant,
    first_generated: Option<std::time::Duration>,
    decode_timing: Option<DecodeTiming>,
    resolver_requested: bool,
    resolver_report: Option<ResolverReport>,
    prefill_timing: Option<PrefillTiming>,
    pending: Vec<u8>,
    content: String,
    /// The reasoning received since the last [`Turn::take_reasoning`], not yet handed out.
    reasoning: String,
    calls: Vec<Value>,
    finish: Option<Finish>,
    done_seen: bool,
    ended: bool,
    /// A line arrived since the last piece was handed out, but it carried no text.
    alive: bool,
    /// A `data:` event that parses arrived since the last piece was handed out.
    progress: bool,
    /// What the last piece handed out by [`Turn::next`] stood for.
    last_was_progress: bool,
    /// When the last `data:` event that parses arrived (or the turn opened).
    last_progress: std::time::Instant,
    /// How long comments alone may keep the turn open.
    no_progress: std::time::Duration,
    reported: Option<Value>,
    model: String,
    /// The model the engine names in its stream (first event that names one).
    served: Option<String>,
    pricing: Option<Pricing>,
    reservation: Reservation,
}

#[cfg(not(target_arch = "wasm32"))]
impl Turn {
    /// How long `:` comments ALONE may keep a turn open, with no `data:` event at all.
    ///
    /// A comment is a sign of life, not progress: an engine (or a proxy in front of it) that
    /// sends `: keep-alive` forever re-arms the HTTP read timeout forever, and a caller that
    /// guards silence around `next()` never fires either. Measured in the V20 review: one hour
    /// of keep-alive, never cut. Ten minutes because OpenRouter sends `: OPENROUTER
    /// PROCESSING` while a reasoning model thinks with its reasoning hidden, and the longest
    /// of those (o1-pro / o3-pro class) think for several minutes before the first token;
    /// ten minutes covers them with room, and stays under the 15 min run budget of a harness,
    /// so a live shell that only guards silence (180 s around `next()`) is still bounded.
    pub const NO_PROGRESS_LIMIT: std::time::Duration = std::time::Duration::from_secs(600);

    /// Sets how long `:` comments alone may keep this turn open ([`Self::NO_PROGRESS_LIMIT`]
    /// by default). Counted from the last `data:` event that parses, or from the opening.
    pub fn with_no_progress_limit(mut self, limit: std::time::Duration) -> Self {
        self.no_progress = limit;
        self
    }

    /// Whether the last piece handed out by [`Self::next`] came from a `data:` event (text,
    /// a tool call fragment, reasoning, usage, a role-only delta): PROGRESS. `false` after an
    /// empty piece that only stood for `:` comments: a sign of life, not progress. A caller
    /// guarding the stream re-arms its silence guard on both, its no-progress guard only on
    /// progress.
    pub fn last_was_progress(&self) -> bool {
        self.last_was_progress
    }

    /// The model the engine runs this turn on.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The model the engine names in its stream, once an event has named one.
    pub fn served(&self) -> Option<&str> {
        self.served.as_deref()
    }

    /// The text received so far, for showing what arrived before a failure.
    pub fn received(&self) -> &str {
        &self.content
    }

    /// From opening the call (including local context validation) to the first
    /// received content, reasoning, or tool-token fragment.
    pub fn first_generated(&self) -> Option<std::time::Duration> {
        self.first_generated
    }

    pub fn decode_timing(&self) -> Option<DecodeTiming> {
        self.decode_timing
    }

    /// The report can arrive with the last choice or in a trailer. Read it after draining the stream.
    pub fn resolver_report(&self) -> Option<&ResolverReport> {
        self.resolver_report.as_ref()
    }

    pub fn prefill_timing(&self) -> Option<PrefillTiming> {
        self.prefill_timing
    }

    pub fn cached_input_tokens(&self) -> Option<u64> {
        self.reported
            .as_ref()
            .and_then(|usage| usage.pointer("/prompt_tokens_details/cached_tokens"))
            .and_then(Value::as_u64)
            .or_else(|| self.prefill_timing().map(|timing| timing.cached_tokens))
    }

    /// Optional explicit cache-creation count. Not part of ordinary OpenAI
    /// usage; an adapter that reports this extension must name the count.
    /// Never infer writes by subtracting reads from input tokens.
    pub fn cache_created_input_tokens(&self) -> Option<u64> {
        self.reported
            .as_ref()
            .and_then(|usage| usage.get("cache_creation_input_tokens"))
            .and_then(Value::as_u64)
    }

    /// The next piece of text, or `None` once the engine has ended the turn.
    ///
    /// An **empty** piece is a sign of life: the engine sent something that is not text —
    /// a tool call fragment, reasoning, a role-only or empty `delta`, usage, or a `:`
    /// keep-alive comment. It is handed out (at most once per network read, never more
    /// often than the text itself would be) so that a caller guarding the stream with its
    /// own silence timeout around `next()` sees the engine talk. A model writing a whole
    /// module in ONE tool call streams for minutes without a single `content` piece: if
    /// `next()` only returned text, that caller would cut it while the engine is talking.
    /// Callers that only want the text can append the empty piece or skip it.
    ///
    /// Keep-alive comments count too, but only as LIFE: they come from the engine side of
    /// the connection (OpenRouter sends `: OPENROUTER PROCESSING` while a reasoning model
    /// thinks), and the HTTP read timeout counts them as activity. They are not progress
    /// ([`Self::last_was_progress`] is `false`): past [`Self::NO_PROGRESS_LIMIT`] without a
    /// single `data:` event, `next()` fails with [`ProviderError::Timeout`] that says so. A
    /// stream of comments alone is therefore bounded even when the caller guards nothing
    /// but silence.
    ///
    /// A stream that stops without `[DONE]` or a finish reason is incomplete. Its text is
    /// available in [`Self::received`], but even a complete-looking tool fragment is unconfirmed.
    pub async fn next(&mut self) -> Result<Option<String>, ProviderError> {
        loop {
            if let Some(piece) = self.take_piece() {
                self.alive = false;
                self.progress = false;
                self.last_was_progress = true;
                return Ok(Some(piece));
            }
            if self.ended {
                if !self.has_terminal() {
                    return Err(ProviderError::StreamCut);
                }
                return Ok(None);
            }
            // Everything buffered is read and none of it was text: say the engine is alive
            // before waiting on the network again.
            if std::mem::take(&mut self.alive) {
                let progressed = std::mem::take(&mut self.progress);
                self.last_was_progress = progressed;
                // Comments only: alive, but has it said anything for too long?
                if !progressed && self.last_progress.elapsed() >= self.no_progress {
                    return Err(ProviderError::Timeout(format!(
                        "aucun progrès depuis {} s : le moteur n'envoie que des signes de vie \
                         (commentaires `:`), ni texte, ni appel d'outil, ni raisonnement",
                        self.no_progress.as_secs()
                    )));
                }
                return Ok(Some(String::new()));
            }
            match self.response.chunk().await {
                Ok(Some(bytes)) => self.pending.extend_from_slice(&bytes),
                Ok(None) => {
                    // The last line may lack its newline: close it, then read what is left.
                    if !self.pending.is_empty() {
                        self.pending.push(b'\n');
                    }
                    self.ended = true;
                }
                Err(_) if self.has_terminal() => {
                    // The engine already closed its answer. The connection can only lose
                    // trailing data, such as the usage report or `[DONE]`.
                    self.pending.clear();
                    self.ended = true;
                }
                Err(error) => return Err(transport(error)),
            }
        }
    }

    /// Settles the budget with the usage the stream reported, and returns the message.
    /// Fails when the turn has not ended yet.
    pub fn complete(self) -> Result<TurnReply, ProviderError> {
        if !self.ended {
            return Err(ProviderError::Parse("tour non terminé".to_string()));
        }
        if !self.has_terminal() {
            return Err(ProviderError::StreamCut);
        }
        let fallback = self.reservation.reserved;
        let usage_measured = has_measured_usage(self.reported.as_ref());
        let usage = match &self.reported {
            Some(reported) => usage_of(&json!({ "usage": reported }), fallback, self.pricing),
            None => fallback,
        };
        let finish = match (self.finish.clone(), self.calls.is_empty()) {
            (Some(finish), _) => finish,
            (None, false) => Finish::ToolCalls,
            (None, true) => Finish::Stop,
        };
        let reply = TurnReply {
            content: self.content.clone(),
            tool_calls: self.calls.clone(),
            finish,
            model: self.model.clone(),
            served: self.served.clone(),
            usage,
            usage_measured,
        };
        self.reservation.settle(usage);
        Ok(reply)
    }

    /// The reasoning the engine streamed since the last call, or `None` if there is none.
    ///
    /// [`Self::next`] hands out the answer text only. A reasoning model can stream for tens of
    /// seconds before its first word of answer; during that time `next` returns empty pieces
    /// (signs of life). A host that wants to SHOW the reasoning while it is written calls this
    /// after each `next`. The reasoning is never part of the answer: [`Self::complete`] leaves
    /// it out, so it never returns to the model as history.
    pub fn take_reasoning(&mut self) -> Option<String> {
        (!self.reasoning.is_empty()).then(|| std::mem::take(&mut self.reasoning))
    }

    /// The tool calls the engine is writing, as received so far.
    ///
    /// [`Self::next`] hands out text only: while the model writes a tool call, it returns
    /// empty pieces (signs of life), and the call itself is only known from
    /// [`Self::complete`], once fully written. A long call (a script, a file) can take tens
    /// of seconds to write. A host that wants to SHOW that a call is being written, and to
    /// time the writing, reads this after each `next`. A draft is not a call: its arguments
    /// are incomplete JSON, so only their size is reported, never their content.
    pub fn tool_drafts(&self) -> Vec<ToolDraft> {
        self.calls
            .iter()
            .enumerate()
            .filter_map(|(index, call)| {
                let name = call["function"]["name"].as_str().unwrap_or_default();
                let arguments = call["function"]["arguments"].as_str().unwrap_or_default();
                // A slot padded for a higher index, with nothing received yet, is not a draft.
                (!name.is_empty() || !arguments.is_empty()).then(|| ToolDraft {
                    index,
                    name: name.to_string(),
                    argument_bytes: arguments.len(),
                })
            })
            .collect()
    }

    fn has_terminal(&self) -> bool {
        self.done_seen || self.finish.is_some()
    }

    /// Reads the complete lines already buffered, and returns the first text piece. Any
    /// other non-blank line (an event without text, a comment) marks the turn `alive`.
    fn take_piece(&mut self) -> Option<String> {
        while let Some(position) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=position).collect();
            let text = String::from_utf8_lossy(&line);
            if !text.trim().is_empty() {
                self.alive = true;
            }
            let Some(data) = text.trim().strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data == "[DONE]" {
                self.done_seen = true;
                self.ended = true;
                self.pending.clear();
                break;
            }
            if data.is_empty() {
                continue;
            }
            let Ok(value) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            if self.served.is_none() {
                self.served = served_of(&value);
            }
            // An event that parses is progress, whatever it carries: text, a tool call
            // fragment, reasoning, usage. A `:` comment never reaches this line.
            self.progress = true;
            self.last_progress = std::time::Instant::now();
            if value.get("usage").is_some_and(|usage| !usage.is_null()) {
                self.reported = value.get("usage").cloned();
            }
            if self.prefill_timing.is_none() {
                self.prefill_timing = PrefillTiming::from_wire(&value);
            }
            if self.resolver_requested && self.resolver_report.is_none() {
                self.resolver_report = ResolverReport::from_wire(&value);
            }
            if let Some(sample) = DecodeTiming::from_wire(&value)
                && self
                    .decode_timing
                    .is_none_or(|last| sample.tokens > last.tokens && sample.ms >= last.ms)
            {
                self.decode_timing = Some(sample);
            }
            // The first finish reason closes the choice. Trailers can still report usage.
            if self.finish.is_some() {
                continue;
            }
            let choice = &value["choices"][0];
            let delta = &choice["delta"];
            if self.first_generated.is_none()
                && (["content", "reasoning_content", "reasoning"]
                    .iter()
                    .any(|field| delta[field].as_str().is_some_and(|piece| !piece.is_empty()))
                    || delta["tool_calls"].as_array().is_some_and(|parts| {
                        parts.iter().any(|part| {
                            ["name", "arguments"].iter().any(|field| {
                                part["function"][field]
                                    .as_str()
                                    .is_some_and(|piece| !piece.is_empty())
                            })
                        })
                    }))
            {
                self.first_generated = Some(self.started.elapsed());
            }
            if let Some(reason) = choice["finish_reason"]
                .as_str()
                .filter(|reason| !reason.is_empty())
            {
                self.finish = Some(Finish::from_reason(reason));
            }
            if let Some(parts) = delta["tool_calls"].as_array() {
                self.join_tool_calls(parts);
            }
            // llama.cpp and DeepSeek name it `reasoning_content`, OpenRouter `reasoning`.
            for field in ["reasoning_content", "reasoning"] {
                if let Some(piece) = delta[field].as_str().filter(|piece| !piece.is_empty()) {
                    self.reasoning.push_str(piece);
                }
            }
            if let Some(piece) = delta["content"].as_str().filter(|text| !text.is_empty()) {
                self.content.push_str(piece);
                return Some(piece.to_string());
            }
        }
        None
    }

    /// Tool calls arrive in fragments, indexed: the name and the arguments are joined here.
    fn join_tool_calls(&mut self, parts: &[Value]) {
        for part in parts {
            let index = part["index"].as_u64().unwrap_or(0) as usize;
            while self.calls.len() <= index {
                self.calls.push(json!({
                    "id": "", "type": "function",
                    "function": { "name": "", "arguments": "" }
                }));
            }
            let call = &mut self.calls[index];
            if let Some(id) = part["id"].as_str() {
                call["id"] = Value::String(id.to_string());
            }
            if let Some(name) = part["function"]["name"].as_str() {
                call["function"]["name"] = Value::String(name.to_string());
            }
            if let Some(fragment) = part["function"]["arguments"].as_str() {
                let mut joined = call["function"]["arguments"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                joined.push_str(fragment);
                call["function"]["arguments"] = Value::String(joined);
            }
        }
    }
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
impl Completion for ProviderClient {
    async fn complete(&self, system: &str, request: &str) -> Result<String, String> {
        self.chat(ChatRequest::new(system, request))
            .await
            .map(|response| response.text)
            .map_err(|error| error.to_string())
    }
}

#[cfg(unix)]
mod local_chat;
#[cfg(unix)]
pub use local_chat::{ChatHead, LocalChat};
