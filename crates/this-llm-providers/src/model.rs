//! What an engine says about its models, and whether a prompt fits them.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A model as an engine announces it. Every field but the id is optional: engines
/// disagree, and a missing window is "unknown", never "zero".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub context_window: Option<u32>,
    /// Per-slot limit reported by the running llama.cpp server, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
    /// What the model reads, as the engine announces it (`architecture.input_modalities`:
    /// llama.cpp, OpenRouter). `None`: the engine said nothing, which is "unknown", never
    /// "text only" — two models behind one provider differ (one hears, the others see), so
    /// the answer belongs to the model, and silence must not close a door. Absent from the
    /// JSON when unknown, so a `ModelInfo` stored before this field still reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_modalities: Option<Vec<Modality>>,
    /// What the model produces (`architecture.output_modalities`). Same rule: `None` is
    /// unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_modalities: Option<Vec<Modality>>,
}

impl ModelInfo {
    /// Does the model announce that it reads images? `None`: it announced no input
    /// modalities at all, so nothing is known; `Some(false)`: it announced some, and
    /// images are not among them.
    pub fn accepts_images(&self) -> Option<bool> {
        self.announces_input(&Modality::Image)
    }

    /// Does the model announce that it hears a sound joined to a message? `None`: unknown.
    pub fn accepts_audio(&self) -> Option<bool> {
        self.announces_input(&Modality::Audio)
    }

    /// Does the model announce that it reads video? `None`: unknown.
    pub fn accepts_video(&self) -> Option<bool> {
        self.announces_input(&Modality::Video)
    }

    fn announces_input(&self, modality: &Modality) -> Option<bool> {
        self.input_modalities
            .as_ref()
            .map(|announced| announced.contains(modality))
    }
}

/// One medium a model reads or produces. The known ones are named; anything else an engine
/// invents (`file`, `embeddings`, tomorrow's word) is kept as it was said rather than
/// refused: a catalogue must not become unreadable because one model has a new sense.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Modality {
    Text,
    Image,
    Audio,
    Video,
    /// A word this crate does not know, lowercased and trimmed.
    Other(String),
}

impl Modality {
    /// The word as engines write it.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Text => "text",
            Self::Image => "image",
            Self::Audio => "audio",
            Self::Video => "video",
            Self::Other(word) => word,
        }
    }
}

impl From<String> for Modality {
    fn from(word: String) -> Self {
        Self::from(word.as_str())
    }
}

impl From<&str> for Modality {
    fn from(word: &str) -> Self {
        let word = word.trim().to_ascii_lowercase();
        match word.as_str() {
            "text" => Self::Text,
            "image" => Self::Image,
            "audio" => Self::Audio,
            "video" => Self::Video,
            _ => Self::Other(word),
        }
    }
}

impl From<Modality> for String {
    fn from(modality: Modality) -> Self {
        modality.as_str().to_string()
    }
}

/// Whether a medium may be sent, from the two voices that can say so: the MODEL's own
/// announcement (read in the catalogue) and the PROVIDER-level setting (`vision`, `audio`
/// in the configuration).
///
/// The model wins whenever it spoke, yes or no: it is the one that will read the medium,
/// and one provider serves models that differ. The provider setting is the fallback for a
/// model that announced nothing (or a catalogue that was not asked). `None`: nobody knows —
/// the medium is sent and the engine answers for itself.
pub fn resolve_capability(model: Option<bool>, provider: Option<bool>) -> Option<bool> {
    model.or(provider)
}

/// The body of a `/models` answer does not describe models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    NoModelList,
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("la réponse ne contient ni `data` ni `models`")
    }
}

impl std::error::Error for ParseError {}

/// Reads a `/models` answer. Accepts the OpenAI shape (`data[].id`, used by vLLM,
/// LM Studio, llama.cpp, OpenRouter) and the Ollama native shape (`models[].model`).
///
/// The context window is read from whichever key the engine uses: `context_length`
/// (LM Studio, OpenRouter), `max_model_len` (vLLM), `meta.n_ctx` (llama.cpp).
pub fn parse_models(body: &Value) -> Result<Vec<ModelInfo>, ParseError> {
    let items = body
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| body.get("models").and_then(Value::as_array))
        .ok_or(ParseError::NoModelList)?;
    Ok(items.iter().filter_map(model_from).collect())
}

/// How an engine says "there is more": a cursor to send back, or a link to follow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextPage {
    /// A query parameter to add to the same request (`after_id=…`, `pageToken=…`).
    Cursor { param: &'static str, value: String },
    /// An absolute link the engine gave. The caller follows it only on the engine's own origin.
    Link(String),
}

/// Reads the pagination of a `/models` answer, whichever dialect the engine speaks. `None`:
/// the answer is the last page (or the engine does not paginate, which is most of them).
///
/// - `nextPageToken` (Google, Fireworks) → `pageToken`; `next_page_token` (Cohere…) → `page_token`;
/// - `has_more: true` + `last_id` (Anthropic) → `after_id`;
/// - a `next` link (`next`, `links.next`, `pagination.next`, `paging.next`).
///
/// An empty token or a `has_more` without `last_id` is NOT a next page: asking again would
/// return the same page.
pub fn next_page(body: &Value) -> Option<NextPage> {
    let text = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    for (key, param) in [
        ("nextPageToken", "pageToken"),
        ("next_page_token", "page_token"),
    ] {
        if let Some(value) = text(body.get(key)) {
            return Some(NextPage::Cursor { param, value });
        }
    }
    if body.get("has_more").and_then(Value::as_bool) == Some(true)
        && let Some(value) = text(body.get("last_id"))
    {
        return Some(NextPage::Cursor {
            param: "after_id",
            value,
        });
    }
    for pointer in ["/next", "/links/next", "/pagination/next", "/paging/next"] {
        if let Some(url) = text(body.pointer(pointer))
            && (url.starts_with("http://") || url.starts_with("https://"))
        {
            return Some(NextPage::Link(url));
        }
    }
    None
}

fn model_from(item: &Value) -> Option<ModelInfo> {
    let id = ["id", "model", "name"]
        .iter()
        .find_map(|key| item.get(*key).and_then(Value::as_str))?
        .trim();
    if id.is_empty() {
        return None;
    }
    let active_context_window = item.pointer("/meta/n_ctx").and_then(as_positive);
    let context_window = [
        "context_length",
        "max_model_len",
        "max_context_length",
        "context_window",
    ]
    .iter()
    .find_map(|key| item.get(*key).and_then(as_positive))
    // llama.cpp: `meta.n_ctx` is the window the server really runs with (per slot);
    // `n_ctx_train` is what the weights allow, possibly more than is served.
    .or(active_context_window)
    .or_else(|| item.pointer("/meta/n_ctx_train").and_then(as_positive));
    let max_output_tokens = item
        .pointer("/top_provider/max_completion_tokens")
        .and_then(as_positive);
    Some(ModelInfo {
        id: id.to_string(),
        context_window,
        active_context_window,
        max_output_tokens,
        input_modalities: modalities_at(item, "/architecture/input_modalities"),
        output_modalities: modalities_at(item, "/architecture/output_modalities"),
    })
}

/// The modalities announced at `pointer`. Absent, not a list, or a list with no word in
/// it: `None` — an empty announcement says nothing, it does not say "nothing is read"
/// (the same rule as a zero window). An entry that is not a string is skipped, an unknown
/// word is kept ([`Modality::Other`]): neither fails the catalogue.
fn modalities_at(item: &Value, pointer: &str) -> Option<Vec<Modality>> {
    let mut announced: Vec<Modality> = Vec::new();
    for word in item.pointer(pointer)?.as_array()? {
        let Some(word) = word.as_str().filter(|word| !word.trim().is_empty()) else {
            continue;
        };
        let modality = Modality::from(word);
        if !announced.contains(&modality) {
            announced.push(modality);
        }
    }
    (!announced.is_empty()).then_some(announced)
}

fn as_positive(value: &Value) -> Option<u32> {
    value
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
}

/// An estimate of the tokens in `text`: three characters per token, rounded up.
///
/// Deliberately pessimistic. It decides what is refused *before* a call, so an
/// overestimate costs a refusal that could have passed; an underestimate costs an
/// engine error after the money is spent.
pub fn estimate_tokens(text: &str) -> u32 {
    let chars = text.chars().count();
    u32::try_from(chars.div_ceil(3)).unwrap_or(u32::MAX)
}

/// Whether a request fits a context window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextFit {
    /// Fits, with `headroom` tokens still free.
    Fits { headroom: u32 },
    /// Does not fit: `needed` tokens (input + reserved output) for a `window`.
    TooLong { needed: u32, window: u32 },
}

/// The window must hold the input **and** the output the request reserves.
pub fn fit(input_tokens: u32, max_output_tokens: u32, window: u32) -> ContextFit {
    let needed = input_tokens.saturating_add(max_output_tokens);
    if needed <= window {
        ContextFit::Fits {
            headroom: window - needed,
        }
    } else {
        ContextFit::TooLong { needed, window }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_openai_shape_is_read_with_its_window() {
        let body = json!({"data": [
            {"id": "qwen3-27b", "max_model_len": 32768},
            {"id": "openrouter/x", "context_length": 128000,
             "top_provider": {"max_completion_tokens": 8192}},
            {"id": "bare-model"},
        ]});
        let models = parse_models(&body).expect("liste lisible");
        assert_eq!(models.len(), 3);
        assert_eq!(models[0].context_window, Some(32768));
        assert_eq!(models[1].context_window, Some(128000));
        assert_eq!(models[1].max_output_tokens, Some(8192));
        assert_eq!(models[2].context_window, None, "inconnue, pas zéro");
    }

    #[test]
    fn the_ollama_shape_and_llama_cpp_window_are_read() {
        let body = json!({"models": [{"model": "llama3.2"}]});
        let models = parse_models(&body).expect("liste lisible");
        assert_eq!(models[0].id, "llama3.2");

        // The window the server runs with wins over what the weights were trained for
        // (llama-server --ctx-size 786432 --parallel 3: 262144 per slot).
        let body =
            json!({"data": [{"id": "gguf", "meta": {"n_ctx": 262144, "n_ctx_train": 1048576}}]});
        let model = parse_models(&body).unwrap().remove(0);
        assert_eq!(model.context_window, Some(262144));
        assert_eq!(model.active_context_window, Some(262144));

        let body = json!({"data": [{"id": "gguf", "meta": {"n_ctx_train": 4096}}]});
        let model = parse_models(&body).unwrap().remove(0);
        assert_eq!(model.context_window, Some(4096));
        assert_eq!(model.active_context_window, None);
    }

    #[test]
    fn an_answer_without_a_list_is_refused() {
        assert_eq!(
            parse_models(&json!({"error": "nope"})),
            Err(ParseError::NoModelList)
        );
    }

    #[test]
    fn a_zero_window_is_unknown_not_zero() {
        let body = json!({"data": [{"id": "m", "context_length": 0}]});
        assert_eq!(parse_models(&body).unwrap()[0].context_window, None);
    }

    #[test]
    fn the_estimate_is_pessimistic_and_rounds_up() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abc"), 1);
        assert_eq!(estimate_tokens("abcd"), 2);
        // Accents count as characters, not bytes: "é" is one character.
        assert_eq!(estimate_tokens("été"), 1);
    }

    #[test]
    fn a_request_must_hold_its_output_too() {
        assert_eq!(fit(100, 100, 300), ContextFit::Fits { headroom: 100 });
        assert_eq!(
            fit(250, 100, 300),
            ContextFit::TooLong {
                needed: 350,
                window: 300
            }
        );
        assert_eq!(
            fit(u32::MAX, 1, 300),
            ContextFit::TooLong {
                needed: u32::MAX,
                window: 300
            }
        );
    }

    #[test]
    fn next_page_lit_chaque_dialecte() {
        assert_eq!(
            next_page(&json!({"data": [], "has_more": true, "last_id": "m9"})),
            Some(NextPage::Cursor {
                param: "after_id",
                value: "m9".into()
            })
        );
        assert_eq!(
            next_page(&json!({"models": [], "nextPageToken": "abc"})),
            Some(NextPage::Cursor {
                param: "pageToken",
                value: "abc".into()
            })
        );
        assert_eq!(
            next_page(&json!({"models": [], "next_page_token": "xyz"})),
            Some(NextPage::Cursor {
                param: "page_token",
                value: "xyz".into()
            })
        );
        assert_eq!(
            next_page(&json!({"data": [], "links": {"next": "https://h/v1/models?p=2"}})),
            Some(NextPage::Link("https://h/v1/models?p=2".into()))
        );
    }

    #[test]
    fn next_page_ne_rend_rien_quand_il_n_y_a_pas_de_page_suivante() {
        // Dernière page, jeton vide, `has_more` sans `last_id` : redemander rendrait la même page.
        assert_eq!(next_page(&json!({"data": []})), None);
        assert_eq!(
            next_page(&json!({"data": [], "has_more": false, "last_id": "m"})),
            None
        );
        assert_eq!(next_page(&json!({"data": [], "has_more": true})), None);
        assert_eq!(next_page(&json!({"nextPageToken": "  "})), None);
        // Un lien relatif ou d'un autre schéma n'est pas suivi.
        assert_eq!(next_page(&json!({"next": "/v1/models?p=2"})), None);
        assert_eq!(next_page(&json!({"next": null})), None);
    }

    /// The three items a llama.cpp relay really answered (trimmed to what is read).
    fn the_measured_catalogue() -> Value {
        json!({"object": "list", "data": [
            {"id": "inkling-2-mini-uncensored",
             "architecture": {"input_modalities": ["text", "image", "video"],
                              "output_modalities": ["text"]},
             "meta": {"n_ctx": 524288, "n_ctx_train": 1048576}},
            {"id": "qwen4-35b-a3b",
             "architecture": {"input_modalities": ["text", "image", "video"],
                              "output_modalities": ["text"]},
             "meta": {"n_ctx": 131072, "n_ctx_train": 1048576}},
            {"id": "voxtral-mini-3b",
             "architecture": {"input_modalities": ["text", "audio"],
                              "output_modalities": ["text"]},
             "meta": {"n_ctx": 8192}},
        ]})
    }

    #[test]
    fn two_models_behind_one_engine_announce_different_senses() {
        let models = parse_models(&the_measured_catalogue()).expect("liste lisible");
        assert_eq!(models.len(), 3);
        for seeing in &models[..2] {
            assert_eq!(
                seeing.input_modalities,
                Some(vec![Modality::Text, Modality::Image, Modality::Video]),
                "{}",
                seeing.id
            );
            assert_eq!(seeing.output_modalities, Some(vec![Modality::Text]));
            assert_eq!(seeing.accepts_images(), Some(true));
            assert_eq!(seeing.accepts_video(), Some(true));
            assert_eq!(
                seeing.accepts_audio(),
                Some(false),
                "annoncé, et sans audio"
            );
        }
        let hearing = &models[2];
        assert_eq!(hearing.id, "voxtral-mini-3b");
        assert_eq!(
            hearing.input_modalities,
            Some(vec![Modality::Text, Modality::Audio])
        );
        assert_eq!(hearing.accepts_audio(), Some(true));
        assert_eq!(hearing.accepts_images(), Some(false));
        assert_eq!(hearing.accepts_video(), Some(false));
        // The windows are still read beside the modalities.
        assert_eq!(models[0].active_context_window, Some(524288));
        assert_eq!(hearing.context_window, Some(8192));
    }

    #[test]
    fn a_model_that_announces_no_modality_is_unknown_not_blind() {
        for item in [
            json!({"id": "bare"}),
            json!({"id": "bare", "architecture": {}}),
            json!({"id": "bare", "architecture": {"input_modalities": []}}),
            json!({"id": "bare", "architecture": {"input_modalities": "image"}}),
            json!({"id": "bare", "architecture": {"input_modalities": [null, 3, " "]}}),
        ] {
            let model = parse_models(&json!({"data": [item.clone()]}))
                .unwrap()
                .remove(0);
            assert_eq!(model.input_modalities, None, "{item}");
            assert_eq!(model.output_modalities, None, "{item}");
            assert_eq!(model.accepts_images(), None, "{item}");
            assert_eq!(model.accepts_audio(), None, "{item}");
            assert_eq!(model.accepts_video(), None, "{item}");
        }
    }

    #[test]
    fn an_unknown_modality_word_is_kept_and_fails_nothing() {
        let body = json!({"data": [{"id": "m", "architecture": {
            "input_modalities": ["Text", " IMAGE ", "smell", 7, "image"],
            "output_modalities": ["text", "embeddings"],
        }}]});
        let model = parse_models(&body).expect("liste lisible").remove(0);
        assert_eq!(
            model.input_modalities,
            Some(vec![
                Modality::Text,
                Modality::Image,
                Modality::Other("smell".into())
            ]),
            "casse et espaces tolérés, doublon et non-chaîne écartés"
        );
        assert_eq!(
            model.output_modalities,
            Some(vec![Modality::Text, Modality::Other("embeddings".into())])
        );
        assert_eq!(model.accepts_images(), Some(true));
        assert_eq!(model.accepts_audio(), Some(false));
    }

    #[test]
    fn a_model_stored_before_modalities_still_reads_and_writes_the_same() {
        let stored = json!({"id": "old", "context_window": 8192, "max_output_tokens": null});
        let model: ModelInfo = serde_json::from_value(stored).expect("ancien JSON lisible");
        assert_eq!(model.id, "old");
        assert_eq!(model.input_modalities, None);
        assert_eq!(model.output_modalities, None);
        let written = serde_json::to_value(&model).unwrap();
        assert!(written.get("input_modalities").is_none(), "{written}");
        assert!(written.get("output_modalities").is_none(), "{written}");
    }

    #[test]
    fn announced_modalities_survive_a_round_trip_unknown_words_included() {
        let mut model = parse_models(&the_measured_catalogue()).unwrap().remove(2);
        model
            .input_modalities
            .as_mut()
            .unwrap()
            .push(Modality::Other("smell".into()));
        let written = serde_json::to_value(&model).unwrap();
        assert_eq!(
            written["input_modalities"],
            json!(["text", "audio", "smell"])
        );
        assert_eq!(written["output_modalities"], json!(["text"]));
        let back: ModelInfo = serde_json::from_value(written).unwrap();
        assert_eq!(back, model);
    }

    #[test]
    fn the_model_speaks_before_the_provider_which_only_fills_its_silence() {
        // The model said yes: a provider declared blind does not close the door.
        assert_eq!(resolve_capability(Some(true), Some(false)), Some(true));
        assert_eq!(resolve_capability(Some(true), None), Some(true));
        // The model said no: a provider declared seeing does not open it.
        assert_eq!(resolve_capability(Some(false), Some(true)), Some(false));
        assert_eq!(resolve_capability(Some(false), None), Some(false));
        // The model said nothing: the provider setting is the answer.
        assert_eq!(resolve_capability(None, Some(true)), Some(true));
        assert_eq!(resolve_capability(None, Some(false)), Some(false));
        // Nobody knows: unknown, the engine will answer for itself.
        assert_eq!(resolve_capability(None, None), None);
    }
}
