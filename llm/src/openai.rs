use serde::Deserialize;
use serde_json::{Value, json};

use crate::http::{self, Client, invalid};
use crate::{Answer, Llm, LlmError, Request, ToolCall, Usage};

/// OpenAI's Responses API.
///
/// Requests ask OpenAI not to store the responses (`store: false`).
pub struct OpenAi {
    client: Client,
    model: String,
}

impl OpenAi {
    /// Model used unless [`with_model`](Self::with_model) is called.
    pub const DEFAULT_MODEL: &str = "gpt-6-luna";

    /// Creates a client using [`DEFAULT_MODEL`](Self::DEFAULT_MODEL).
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            client: Client::new("https://api.openai.com/v1", http::bearer(api_key.into())),
            model: Self::DEFAULT_MODEL.into(),
        }
    }

    /// Same as [`new`](Self::new), with the key from `OPENAI_API_KEY`.
    ///
    /// # Errors
    ///
    /// Returns [`LlmError::MissingApiKey`] if the variable is missing or empty.
    pub fn from_env() -> Result<Self, LlmError> {
        http::api_key("OPENAI_API_KEY").map(Self::new)
    }

    /// Uses another model. It must support function calling.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = model.into();
        self
    }

    /// Uses another server, e.g. a proxy. It will receive the API key.
    ///
    /// The default is `https://api.openai.com/v1`.
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.client.base_url = base_url.into();
        self
    }
}

impl Llm for OpenAi {
    fn call_tool(&mut self, request: &Request) -> Result<Answer, LlmError> {
        let body = self
            .client
            .post("/responses", &body(&self.model, request))?;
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
                "type": "function",
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.parameters,
                "strict": true,
            })
        })
        .collect();

    let input = match request.images.is_empty() {
        true => json!(request.user),
        false => {
            let mut content = vec![json!({ "type": "input_text", "text": request.user })];
            content.extend(request.images.iter().map(|image| {
                json!({
                    "type": "input_image",
                    "image_url": http::data_url(image),
                    "detail": "high",
                })
            }));
            json!([{ "role": "user", "content": content }])
        }
    };

    json!({
        "model": model,
        "instructions": request.system,
        "input": input,
        "tools": tools,
        "tool_choice": "required",
        "parallel_tool_calls": false,
        "store": false,
    })
}

#[derive(Deserialize)]
struct Response {
    output: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Item {
    FunctionCall {
        name: String,
        arguments: Value,
    },
    /// Reasoning, messages...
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
        /// All of them.
        input_tokens: u64,
        input_tokens_details: Details,
        /// Including reasoning.
        output_tokens: u64,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Details {
        cached_tokens: u64,
        cache_write_tokens: u64,
    }

    let Billed { usage } = http::usage(body);
    let details = usage.input_tokens_details;
    Usage {
        input: usage
            .input_tokens
            .saturating_sub(details.cached_tokens + details.cache_write_tokens),
        cached_input: details.cached_tokens,
        cache_writes: details.cache_write_tokens,
        output: usage.output_tokens,
    }
}

fn parse(body: &str) -> Result<ToolCall, LlmError> {
    let response: Response = serde_json::from_str(body).map_err(invalid)?;
    let (name, arguments) = response
        .output
        .into_iter()
        .find_map(|item| match item {
            Item::FunctionCall { name, arguments } => Some((name, arguments)),
            Item::Other => None,
        })
        .ok_or_else(|| LlmError::InvalidResponse("no tool was called".into()))?;

    http::tool_call(name, arguments)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn function_call_is_found_among_other_items() {
        let body = json!({ "status": "completed", "output": [
            { "type": "reasoning", "id": "rs_1", "summary": [] },
            {
                "type": "function_call",
                "id": "fc_1",
                "call_id": "call_1",
                "name": "sleep",
                "arguments": r#"{"minutes": 5}"#,
            },
        ]});

        let call = parse(&body.to_string()).unwrap();
        assert_eq!(call.name, "sleep");
        assert_eq!(call.arguments, json!({ "minutes": 5 }));
    }

    #[test]
    fn unusable_responses_are_errors() {
        for body in [
            "not json",
            r#"{"output": []}"#,
            r#"{"output": [{"type": "message", "content": []}]}"#,
            r#"{"output": [{"type": "function_call", "name": "a", "arguments": "{broken"}]}"#,
        ] {
            assert!(
                matches!(parse(body), Err(LlmError::InvalidResponse(_))),
                "{body}"
            );
        }
    }
}
