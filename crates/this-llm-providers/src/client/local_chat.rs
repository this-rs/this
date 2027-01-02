//! Only the authenticated child can consume this prepared request. The
//! ProviderClient supplies the ledger and model policy, never the connection.
use super::{ProviderClient, Reservation, Turn, TurnRequest};
use crate::jspace::{LocalJspace, NativeStateRef, PrivateUnixEndpoint, RecallError};
use serde_json::{Value, json};
use std::time::Instant;

type Engine = LocalJspace<PrivateUnixEndpoint>;

pub struct LocalChat<'a> {
    client: &'a ProviderClient,
    engine: &'a Engine,
    body: Value,
    model: String,
    input: u32,
    reservation: Reservation,
}

/// A capability tied to one engine instance and one exact prefix.
pub struct ChatHead {
    reference: NativeStateRef,
    endpoint: PrivateUnixEndpoint,
    prefix: Value,
    tokens: u64,
}

impl ChatHead {
    pub fn tokens(&self) -> u64 {
        self.tokens
    }
}

impl TurnRequest {
    /// Count the full templated chat on the supervised child before reserving
    /// its budget. No model discovery or HTTP on the generic provider.
    pub async fn prepare_local<'a>(
        self,
        client: &'a ProviderClient,
        engine: &'a Engine,
        kwargs: &Value,
        window: u32,
        reuse_slot: bool,
    ) -> Result<LocalChat<'a>, RecallError> {
        let config = client.config();
        let model = self.model.clone().ok_or(RecallError::Input)?;
        let output = self.max_output_tokens.ok_or(RecallError::Input)?;
        if !config.enabled
            || !config.literal_loopback()
            || config.preset != this_llm::Preset::OpenAiCompatible
            || config.model.as_ref() != Some(&model)
            || !kwargs.is_object()
            || output == 0
            || output > config.budget.max_output_tokens
            || !self.messages.as_array().is_some_and(|a| {
                !a.is_empty()
                    && a.iter().all(|m| {
                        m.get("images").is_none()
                            && m.get("audio").is_none()
                            && m["content"].is_string()
                    })
            })
        {
            return Err(RecallError::Input);
        }
        let mut body = client.body(&model, self.messages.clone(), &self, output, true);
        body["chat_template_kwargs"] = kwargs.clone();
        body["stream_options"] = json!({"include_usage":true});
        body["cache_prompt"] = json!(reuse_slot);
        body["seed"] = json!(1);
        if serde_json::to_vec(&body)
            .map_err(|_| RecallError::Input)?
            .len()
            > 2_097_152
        {
            return Err(RecallError::Input);
        }
        #[derive(serde::Deserialize)]
        struct Count {
            input_tokens: u32,
        }
        let Count {
            input_tokens: input,
        } = engine
            .post_at("http://localhost/v1/chat/completions/input_tokens", &body)
            .await?;
        let limit = window.min(config.context_window.unwrap_or(window));
        if input == 0 || input.checked_add(output).is_none_or(|n| n > limit) {
            return Err(RecallError::Input);
        }
        let reservation = client
            .reserve_turn(input, output)
            .map_err(|_| RecallError::Input)?;
        Ok(LocalChat {
            client,
            engine,
            body,
            model,
            input,
            reservation,
        })
    }
}

impl LocalChat<'_> {
    pub fn input_tokens(&self) -> u32 {
        self.input
    }

    fn prefix(&self) -> Result<Value, RecallError> {
        let first = &self.body["messages"][0];
        if first["role"] != "system" {
            return Err(RecallError::Input);
        }
        let mut prefix = json!({"messages":[first],"extract_only":true});
        for key in ["model", "tools", "tool_choice", "chat_template_kwargs"] {
            if let Some(value) = self.body.get(key) {
                prefix[key] = value.clone();
            }
        }
        Ok(prefix)
    }

    pub async fn extract(&self) -> Result<ChatHead, RecallError> {
        let prefix = self.prefix()?;
        let (reference, tokens) = self.engine.save_chat_prefix(&prefix).await?;
        if tokens >= u64::from(self.input) {
            return Err(RecallError::Protocol);
        }
        Ok(ChatHead {
            reference,
            endpoint: self.engine.endpoint(),
            prefix,
            tokens,
        })
    }

    pub fn matches(&self, head: &ChatHead) -> bool {
        head.endpoint == self.engine.endpoint()
            && head.tokens < u64::from(self.input)
            && self.prefix().is_ok_and(|prefix| prefix == head.prefix)
    }

    /// The reference is added here, never in the routable TurnRequest.
    pub async fn open(mut self, head: Option<&ChatHead>) -> Result<Turn, RecallError> {
        if let Some(head) = head {
            if !self.matches(head) {
                return Err(RecallError::Input);
            }
            self.body["state_head"] = json!(head.reference.as_str());
        }
        self.engine.endpoint().check()?;
        let started = Instant::now();
        let response = self
            .engine
            .http
            .post("http://localhost/v1/chat/completions")
            .json(&self.body)
            .send()
            .await
            .map_err(|_| RecallError::Transport)?;
        if !response.status().is_success() {
            return Err(RecallError::Http(response.status().as_u16()));
        }
        self.engine.endpoint().check()?;
        Ok(self
            .client
            .start_stream(response, started, self.model, self.reservation, false))
    }
}
