use std::str::FromStr;

use crate::{Anthropic, Llm, LlmError, Mistral, OpenAi};

/// The available providers, to choose one at runtime.
///
/// Parsed from its lowercase name: `mistral`, `openai` or `anthropic`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Provider {
    /// See [`Mistral`]. The default.
    #[default]
    Mistral,
    /// See [`OpenAi`].
    OpenAi,
    /// See [`Anthropic`].
    Anthropic,
}

impl Provider {
    /// Connects to the provider, with the API key from its environment
    /// variable. Without a `model`, the provider's default one is used.
    ///
    /// # Errors
    ///
    /// Returns [`LlmError::MissingApiKey`] if the key is missing.
    pub fn connect(self, model: Option<&str>) -> Result<Box<dyn Llm>, LlmError> {
        Ok(match self {
            Self::Mistral => {
                Box::new(Mistral::from_env()?.with_model(model.unwrap_or(Mistral::DEFAULT_MODEL)))
            }
            Self::OpenAi => {
                Box::new(OpenAi::from_env()?.with_model(model.unwrap_or(OpenAi::DEFAULT_MODEL)))
            }
            Self::Anthropic => Box::new(
                Anthropic::from_env()?.with_model(model.unwrap_or(Anthropic::DEFAULT_MODEL)),
            ),
        })
    }
}

impl FromStr for Provider {
    type Err = LlmError;

    fn from_str(name: &str) -> Result<Self, LlmError> {
        match name {
            "mistral" => Ok(Self::Mistral),
            "openai" => Ok(Self::OpenAi),
            "anthropic" => Ok(Self::Anthropic),
            _ => Err(LlmError::UnknownProvider(name.into())),
        }
    }
}

/// Connects to the provider described by the environment:
///
/// - `LLM_PROVIDER`: `mistral` (default), `openai` or `anthropic`;
/// - `LLM_MODEL`: a model of this provider, instead of its default one;
/// - `MISTRAL_API_KEY`, `OPENAI_API_KEY` or `ANTHROPIC_API_KEY`: the provider's
///   API key.
///
/// This does not read `.env` files: a program that wants to must load them
/// first, as `examples/agent.rs` does.
///
/// # Errors
///
/// Returns [`LlmError::UnknownProvider`] or [`LlmError::MissingApiKey`].
pub fn from_env() -> Result<Box<dyn Llm>, LlmError> {
    let variable = |name| std::env::var(name).ok().filter(|value| !value.is_empty());

    let provider = match variable("LLM_PROVIDER") {
        Some(name) => name.parse()?,
        None => Provider::default(),
    };
    provider.connect(variable("LLM_MODEL").as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mistral_is_the_default() {
        assert_eq!(Provider::default(), Provider::Mistral);
    }

    #[test]
    fn providers_are_parsed_by_name() {
        assert_eq!("mistral".parse::<Provider>().unwrap(), Provider::Mistral);
        assert_eq!("openai".parse::<Provider>().unwrap(), Provider::OpenAi);
        assert_eq!(
            "anthropic".parse::<Provider>().unwrap(),
            Provider::Anthropic
        );
        assert!(matches!(
            "skynet".parse::<Provider>(),
            Err(LlmError::UnknownProvider(name)) if name == "skynet"
        ));
    }
}
