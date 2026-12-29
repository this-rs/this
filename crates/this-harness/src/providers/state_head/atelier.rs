//! Native host adapter for the local branch of Atelier's chat_stream_interne.
//! The caller resolves the effective route, owner and offered tools first.
//! No webview field can authorize memory or supply a native reference.
use super::*;
use crate::{Message, ToolCall, ToolSpec, routing::Route};

/// Native, already resolved fields. Do not deserialize a webview payload
/// directly into this structure. The base thread must be free of old recall.
pub struct AtelierTurn<'a> {
    pub owner: &'a Scope,
    pub provider_id: &'a str,
    pub model: &'a str,
    pub session_id: &'a str,
    pub conversation_id: &'a str,
    pub fallback: bool,
    pub provider_validated_context: bool,
    pub conversation_memory: Option<&'a str>,
    pub messages: &'a Value,
    pub tools: &'a Value,
}

fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str, Failure> {
    v[k].as_str().ok_or_else(denied)
}

fn parse_message(v: &Value) -> Result<Message, Failure> {
    let content = field(v, "content")?;
    Ok(match field(v, "role")? {
        "user" => Message::user(content),
        "system" => Message::system(content),
        "assistant" => {
            let mut calls = Vec::new();
            if let Some(list) = v.get("tool_calls") {
                for c in list.as_array().ok_or_else(denied)? {
                    calls.push(ToolCall {
                        id: field(c, "id")?.into(),
                        name: field(&c["function"], "name")?.into(),
                        arguments: serde_json::from_str(field(&c["function"], "arguments")?)
                            .map_err(|_| denied())?,
                    });
                }
            }
            Message::Assistant {
                content: content.into(),
                calls,
            }
        }
        "tool" => Message::tool(field(v, "tool_call_id")?, content),
        _ => return Err(denied()),
    })
}

impl AtelierTurn<'_> {
    fn request(self, scope: &Scope) -> Result<Request, Failure> {
        if self.owner != scope
            || self.provider_id != scope.provider
            || self.provider_id.starts_with("pair:")
            || self.session_id != scope.session
            || self.conversation_id != scope.conversation
            || self.model != scope.manifest.model
            || self.fallback
            || self.provider_validated_context
            || self.conversation_memory.is_some()
        {
            return Err(denied());
        }
        let mut messages = self
            .messages
            .as_array()
            .ok_or_else(denied)?
            .iter()
            .map(parse_message)
            .collect::<Result<Vec<_>, _>>()?;
        Message::check_thread(&messages).map_err(|_| denied())?;
        let system = if matches!(messages.first(), Some(Message::System { .. })) {
            messages.remove(0).text().to_owned()
        } else {
            String::new()
        };
        let mut tools = Vec::new();
        for v in self.tools.as_array().ok_or_else(denied)? {
            let f = &v["function"];
            tools.push(ToolSpec {
                name: field(f, "name")?.into(),
                description: field(f, "description")?.into(),
                parameters: f["parameters"].clone(),
                parallel_safe: false,
            });
        }
        let r = Request::new(system, messages, tools)
            .with_route(Some(Route::of(self.provider_id, self.model)));
        // Reject any lossy conversion, including unknown fields and attachments.
        if r.openai_messages() != *self.messages
            || r.openai_tools().unwrap_or_else(|| json!([])) != *self.tools
        {
            return Err(denied());
        }
        Ok(r)
    }
}

impl NativeTurns {
    /// Return the private origin to the native host, never serialize it.
    /// Atelier must keep its own delivery authority for the corresponding run.
    pub async fn deliver_atelier(
        &self,
        turn: AtelierTurn<'_>,
        cancel: &Cancel,
        delta: Delta,
    ) -> Result<DeliveredReply, Failure> {
        let r = turn.request(&self.scope)?;
        self.stream_delivered(&r, cancel, delta).await
    }
}
