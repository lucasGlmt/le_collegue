//! What providers have in common: a JSON API authenticated by a header.

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{LlmError, ToolCall};

/// Models that think can take minutes, and giving up is billed all the same.
const TIMEOUT: Duration = Duration::from_secs(300);

pub(crate) struct Client {
    agent: ureq::Agent,
    headers: Vec<(&'static str, String)>,
    pub(crate) base_url: String,
}

impl Client {
    /// The headers, authentication included, are sent with each request.
    pub(crate) fn new(base_url: &str, headers: Vec<(&'static str, String)>) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            // Statuses are checked by hand, to keep the body of errors.
            .http_status_as_error(false)
            .build();

        Self {
            agent: config.into(),
            headers,
            base_url: base_url.into(),
        }
    }

    /// Posts a JSON body and returns the body of the response.
    pub(crate) fn post(&self, path: &str, body: &Value) -> Result<String, LlmError> {
        let mut request = self.agent.post(format!("{}{path}", self.base_url));
        for (name, value) in &self.headers {
            request = request.header(*name, value);
        }
        let mut response = request
            .send_json(body)
            .map_err(|error| LlmError::Transport(error.into()))?;

        let status = response.status();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| LlmError::Transport(error.into()))?;

        if !status.is_success() {
            return Err(LlmError::Status {
                status: status.as_u16(),
                body,
            });
        }
        Ok(body)
    }
}

pub(crate) fn bearer(api_key: String) -> Vec<(&'static str, String)> {
    vec![("authorization", format!("Bearer {api_key}"))]
}

pub(crate) fn api_key(variable: &'static str) -> Result<String, LlmError> {
    match std::env::var(variable) {
        Ok(key) if !key.trim().is_empty() => Ok(key.trim().to_owned()),
        _ => Err(LlmError::MissingApiKey(variable)),
    }
}

/// What an image is, for providers.
pub(crate) fn media_type(image: &[u8]) -> &'static str {
    match image.starts_with(&[0xff, 0xd8]) {
        true => "image/jpeg",
        false => "image/png",
    }
}

/// Encodes an image as an URL that holds it.
pub(crate) fn data_url(image: &[u8]) -> String {
    format!("data:{};base64,{}", media_type(image), base64(image))
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    use base64::Engine;

    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub(crate) fn invalid(error: serde_json::Error) -> LlmError {
    LlmError::InvalidResponse(error.to_string())
}

/// Builds a tool call whose arguments may be an object or encoded JSON.
pub(crate) fn tool_call(name: String, arguments: Value) -> Result<ToolCall, LlmError> {
    let arguments = match arguments {
        Value::String(encoded) => serde_json::from_str(&encoded).map_err(invalid)?,
        arguments => arguments,
    };
    Ok(ToolCall { name, arguments })
}

/// Reads what a response consumed. Not knowing it must not lose the response.
pub(crate) fn usage<T: Default + DeserializeOwned>(body: &str) -> T {
    serde_json::from_str(body).unwrap_or_default()
}
