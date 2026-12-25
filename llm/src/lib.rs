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
mod look;
mod mistral;
mod openai;
mod price;
mod provider;
mod review;

use serde_json::Value;
use thiserror::Error;

pub use anthropic::Anthropic;
pub use brain::LlmBrain;
pub use look::{Look, look};
pub use mistral::Mistral;
pub use openai::OpenAi;
pub use price::{Price, Rates, Usage};
pub use provider::{Provider, Settings, from_env};

/// A language model able to call tools.
pub trait Llm: Send {
    /// Makes the model call exactly one of the request's tools.
    ///
    /// # Errors
    ///
    /// Any [`LlmError`], if the provider did not answer. Implementations don't retry: the engine does, at a
    /// later wake-up.
    fn call_tool(&mut self, request: &Request) -> Result<Answer, LlmError>;
}

impl<L: Llm + ?Sized> Llm for Box<L> {
    fn call_tool(&mut self, request: &Request) -> Result<Answer, LlmError> {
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
    /// PNG or JPEG images to look at, in order. Not all models can.
    pub images: Vec<Vec<u8>>,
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

/// What a provider answered. It is billed even if it is not usable.
#[derive(Debug)]
pub struct Answer {
    /// The tool to call, or [`LlmError::InvalidResponse`].
    pub call: Result<ToolCall, LlmError>,
    /// What it consumed. Zero if the provider did not tell.
    pub usage: Usage,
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
    /// A price is not a number of dollars.
    #[error("invalid price {0:?}: expected dollars per million tokens, such as 0.15")]
    InvalidPrice(String),
    /// Only one of both prices is set.
    #[error("LLM_INPUT_PRICE and LLM_OUTPUT_PRICE go together")]
    IncompletePrice,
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
