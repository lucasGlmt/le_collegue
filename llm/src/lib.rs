//! LLM-powered brains for the [`engine`] crate.
//!
//! - [`Llm`] is what a provider must implement: given a prompt and some tools,
//!   pick one tool to call.
//! - [`LlmBrain`] turns any [`Llm`] into an [`engine::Brain`].
//! - [`Mistral`], [`OpenAi`] and [`Anthropic`] are the available providers.
//! - [`from_env`] picks one from environment variables, Mistral by default.
//!
//! ```no_run
//! use llm::LlmBrain;
//!
//! # fn main() -> Result<(), llm::LlmError> {
//! let brain = LlmBrain::new(llm::from_env()?);
//! # Ok(())
//! # }
//! ```
//!
//! # Adding a provider
//!
//! Implement [`Llm`] by translating a [`Request`] to the provider's format and
//! its response to a [`ToolCall`]. Prompts and decisions are handled by
//! [`LlmBrain`]. Add it to [`Provider`] to make it available to [`from_env`].

#![warn(missing_docs)]

mod anthropic;
mod brain;
mod http;
mod mistral;
mod openai;
mod provider;

use serde_json::Value;
use thiserror::Error;

pub use anthropic::Anthropic;
pub use brain::LlmBrain;
pub use mistral::Mistral;
pub use openai::OpenAi;
pub use provider::{Provider, from_env};

/// A language model able to call tools.
pub trait Llm: Send {
    /// Makes the model call exactly one of the request's tools.
    ///
    /// # Errors
    ///
    /// Any [`LlmError`]. Implementations don't retry: the engine does, at a
    /// later wake-up.
    fn call_tool(&mut self, request: &Request) -> Result<ToolCall, LlmError>;
}

impl<L: Llm + ?Sized> Llm for Box<L> {
    fn call_tool(&mut self, request: &Request) -> Result<ToolCall, LlmError> {
        (**self).call_tool(request)
    }
}

/// What is sent to an [`Llm`], independently of the provider.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// Instructions for the model.
    pub system: String,
    /// The current situation.
    pub user: String,
    /// The tools to choose from.
    pub tools: Vec<Tool>,
}

/// A tool that an [`Llm`] can call.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    /// Unique name.
    pub name: String,
    /// What it does and when to use it.
    pub description: String,
    /// JSON Schema of its arguments. For OpenAI and Anthropic, every object
    /// must require all its properties and set `additionalProperties` to
    /// `false`. Anthropic also rejects `minimum` and `maximum`.
    pub parameters: Value,
}

/// The tool chosen by an [`Llm`].
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// Name of the tool.
    pub name: String,
    /// Its arguments. Models make mistakes: they may not match the schema.
    pub arguments: Value,
}

/// Errors returned by an [`Llm`].
#[derive(Debug, Error)]
pub enum LlmError {
    /// The environment variable holding the API key is missing or empty.
    #[error("environment variable {0} is not set")]
    MissingApiKey(&'static str),
    /// No provider has this name.
    #[error("unknown LLM provider {0:?}")]
    UnknownProvider(String),
    /// The request could not be sent, or its response not received.
    #[error("request failed: {0}")]
    Transport(#[source] engine::BoxError),
    /// The provider answered with an error.
    #[error("provider answered with status {status}: {body}")]
    Status {
        /// HTTP status code.
        status: u16,
        /// Body of the response.
        body: String,
    },
    /// The response is not a usable tool call.
    #[error("invalid response: {0}")]
    InvalidResponse(String),
}
