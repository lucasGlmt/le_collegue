use serde::Deserialize;
use serde_json::{Value, json};

use crate::http::{self, Client, invalid};
use crate::{Answer, Llm, LlmError, Request, ToolCall, Usage};

/// Recent Claude models reject a forced tool choice, so it is asked for.
const CALL_A_TOOL: &str = "Always answer by calling exactly one of the tools.";

/// Anthropic's Messages API, giving access to Claude.
pub struct Anthropic {
    client: Client,
    model: String,
}

impl Anthropic {
    /// Model used unless [`with_model`](Self::with_model) is called.
    pub const DEFAULT_MODEL: &str = "claude-haiku-5-5";

    /// Creates a client using [`DEFAULT_MODEL`](Self::DEFAULT_MODEL).
    pub fn new(api_key: impl Into<String>) -> Self {
        let headers = vec![
            ("x-api-key", api_key.into()),
            ("anthropic-version", "2026-10-21".into()),
        ];

        Self {
            client: Client::new("https://api.anthropic.com/v1", headers),
            model: Self::DEFAULT_MODEL.into(),
        }
    }

    /// Same as [`new`](Self::new), with the key from `ANTHROPIC_API_KEY`.
    ///
    /// # Errors
    ///
    /// Returns [`LlmError::MissingApiKey`] if the variable is missing or empty.
    pub fn from_env() -> Result<Self, LlmError> {
        http::api_key("ANTHROPIC_API_KEY").map(Self::new)
    }

    /// Uses another model. It must support strict tool use.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = model.into();
        self
    }

    /// Uses another server, e.g. a proxy. It will receive the API key.
    ///
    /// The default is `https://api.anthropic.com/v1`.
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.client.base_url = base_url.into();
        self
    }
}

impl Llm for Anthropic {
    fn call_tool(&mut self, request: &Request) -> Result<Answer, LlmError> {
        let body = self.client.post("/messages", &body(&self.model, request))?;
        Ok(Answer {
            call: parse(&body),
            usage: usage(&body),
        })
    }
}

fn body(model: &str, request: &Request) -> Value {
    let tools: Vec<Value> = request
        .tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": tool.parameters,
                "strict": true,
            })
        })
        .collect();

    let user = match request.images.is_empty() {
        true => json!(request.user),
        false => {
            let mut content = vec![json!({ "type": "text", "text": request.user })];
            content.extend(request.images.iter().map(|image| {
                json!({
                    "type": "image",
                    "source": {
                        "type": "base64",
                        "media_type": http::media_type(image),
                        "data": http::base64(image),
                    },
                })
            }));
            json!(content)
        }
    };

    json!({
        "model": model,
        // Includes the model's thinking.
        "max_tokens": 16_000,
        "system": format!("{}\n\n{CALL_A_TOOL}", request.system),
        "messages": [{ "role": "user", "content": user }],
        "tools": tools,
        "tool_choice": { "type": "auto", "disable_parallel_tool_use": true },
    })
}

#[derive(Deserialize)]
struct Message {
    content: Vec<Block>,
    stop_reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    ToolUse {
        name: String,
        input: Value,
    },
    /// Thinking, text...
    #[serde(other)]
    Other,
}

/// What it consumed, whether the rest is usable or not.
fn usage(body: &str) -> Usage {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Billed {
        usage: Tokens,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Tokens {
        /// Those of the cache are apart.
        input_tokens: u64,
        cache_read_input_tokens: Option<u64>,
        cache_creation_input_tokens: Option<u64>,
        /// Including thinking.
        output_tokens: u64,
    }

    let Billed { usage } = http::usage(body);
    Usage {
        input: usage.input_tokens,
        cached_input: usage.cache_read_input_tokens.unwrap_or_default(),
        cache_writes: usage.cache_creation_input_tokens.unwrap_or_default(),
        output: usage.output_tokens,
    }
}

fn parse(body: &str) -> Result<ToolCall, LlmError> {
    let message: Message = serde_json::from_str(body).map_err(invalid)?;

    // With any other reason (refusal, max_tokens...), a tool call may be there
    // but incomplete.
    let reason = message.stop_reason.as_deref().unwrap_or("none");
    if reason != "tool_use" {
        return Err(LlmError::InvalidResponse(format!(
            "no tool was called (stop reason: {reason})"
        )));
    }

    message
        .content
        .into_iter()
        .find_map(|block| match block {
            Block::ToolUse { name, input } => Some(ToolCall {
                name,
                arguments: input,
            }),
            Block::Other => None,
        })
        .ok_or_else(|| LlmError::InvalidResponse("no tool was called".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(stop_reason: &str) -> String {
        json!({
            "type": "message",
            "role": "assistant",
            "stop_reason": stop_reason,
            "content": [
                { "type": "thinking", "thinking": "", "signature": "abc" },
                { "type": "text", "text": "Let me rest." },
                { "type": "tool_use", "id": "toolu_1", "name": "sleep", "input": { "minutes": 5 } },
            ],
        })
        .to_string()
    }

    #[test]
    fn tool_use_is_found_among_other_blocks() {
        let call = parse(&response("tool_use")).unwrap();
        assert_eq!(call.name, "sleep");
        assert_eq!(call.arguments, json!({ "minutes": 5 }));
    }

    #[test]
    fn interrupted_tool_use_is_an_error_naming_the_reason() {
        for reason in ["refusal", "max_tokens", "schema_enforcement_failed"] {
            let error = parse(&response(reason)).unwrap_err().to_string();
            assert!(error.contains(reason), "{error}");
        }
    }

    #[test]
    fn unusable_responses_are_errors() {
        for body in [
            "not json",
            r#"{"stop_reason": "end_turn", "content": [{"type": "text", "text": "Hi"}]}"#,
            r#"{"stop_reason": "tool_use", "content": []}"#,
            r#"{"stop_reason": null, "content": []}"#,
        ] {
            assert!(
                matches!(parse(body), Err(LlmError::InvalidResponse(_))),
                "{body}"
            );
        }
    }
}
