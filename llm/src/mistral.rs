use serde::Deserialize;
use serde_json::{Value, json};

use crate::http::{self, Client, invalid};
use crate::{Answer, Llm, LlmError, Request, ToolCall, Usage};

/// Mistral AI's chat completion API.
pub struct Mistral {
    client: Client,
    model: String,
}

impl Mistral {
    /// Model used unless [`with_model`](Self::with_model) is called.
    pub const DEFAULT_MODEL: &str = "mistral-small-latest";

    /// Creates a client using [`DEFAULT_MODEL`](Self::DEFAULT_MODEL).
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            client: Client::new("https://api.mistral.ai/v1", http::bearer(api_key.into())),
            model: Self::DEFAULT_MODEL.into(),
        }
    }

    /// Same as [`new`](Self::new), with the key from `MISTRAL_API_KEY`.
    ///
    /// # Errors
    ///
    /// Returns [`LlmError::MissingApiKey`] if the variable is missing or empty.
    pub fn from_env() -> Result<Self, LlmError> {
        http::api_key("MISTRAL_API_KEY").map(Self::new)
    }

    /// Uses another model. It must support function calling.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = model.into();
        self
    }

    /// Uses another server, e.g. a proxy. It will receive the API key.
    ///
    /// The default is `https://api.mistral.ai/v1`.
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.client.base_url = base_url.into();
        self
    }
}

impl Llm for Mistral {
    fn call_tool(&mut self, request: &Request) -> Result<Answer, LlmError> {
        let body = self
            .client
            .post("/chat/completions", &body(&self.model, request))?;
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
                "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                },
            })
        })
        .collect();

    let user =
        match request.images.is_empty() {
            true => json!(request.user),
            false => {
                let mut content = vec![json!({ "type": "text", "text": request.user })];
                content.extend(request.images.iter().map(
                    |image| json!({ "type": "image_url", "image_url": http::data_url(image) }),
                ));
                json!(content)
            }
        };

    json!({
        "model": model,
        "messages": [
            { "role": "system", "content": request.system },
            { "role": "user", "content": user },
        ],
        "tools": tools,
        "tool_choice": "any",
        "parallel_tool_calls": false,
    })
}

#[derive(Deserialize)]
struct Completion {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    tool_calls: Option<Vec<Call>>,
}

#[derive(Deserialize)]
struct Call {
    function: Function,
}

#[derive(Deserialize)]
struct Function {
    name: String,
    arguments: Value,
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
        prompt_tokens: u64,
        prompt_tokens_details: Option<Details>,
        completion_tokens: u64,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Details {
        cached_tokens: u64,
    }

    let Billed { usage } = http::usage(body);
    let cached_input = usage
        .prompt_tokens_details
        .unwrap_or_default()
        .cached_tokens;
    Usage {
        input: usage.prompt_tokens.saturating_sub(cached_input),
        cached_input,
        cache_writes: 0,
        output: usage.completion_tokens,
    }
}

fn parse(body: &str) -> Result<ToolCall, LlmError> {
    let completion: Completion = serde_json::from_str(body).map_err(invalid)?;
    let function = completion
        .choices
        .into_iter()
        .next()
        .and_then(|choice| choice.message.tool_calls)
        .and_then(|calls| calls.into_iter().next())
        .ok_or_else(|| LlmError::InvalidResponse("no tool was called".into()))?
        .function;

    http::tool_call(function.name, function.arguments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(arguments: Value) -> String {
        json!({ "choices": [{
            "index": 0,
            "finish_reason": "tool_calls",
            "message": {
                "role": "assistant",
                "content": "",
                "tool_calls": [{
                    "id": "abc",
                    "function": { "name": "sleep", "arguments": arguments },
                }],
            },
        }]})
        .to_string()
    }

    #[test]
    fn arguments_can_be_encoded_or_not() {
        for arguments in [json!({ "minutes": 5 }), json!(r#"{"minutes": 5}"#)] {
            let call = parse(&response(arguments)).unwrap();
            assert_eq!(call.name, "sleep");
            assert_eq!(call.arguments, json!({ "minutes": 5 }));
        }
    }

    #[test]
    fn unusable_responses_are_errors() {
        for body in [
            "not json",
            r#"{"choices": []}"#,
            r#"{"choices": [{"message": {"content": "Hi"}}]}"#,
            r#"{"choices": [{"message": {"tool_calls": null}}]}"#,
            &response(json!("{broken")),
        ] {
            assert!(
                matches!(parse(body), Err(LlmError::InvalidResponse(_))),
                "{body}"
            );
        }
    }
}
