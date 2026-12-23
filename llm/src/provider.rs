use std::fmt;
use std::str::FromStr;

use crate::price::rate;
use crate::{Anthropic, Llm, LlmError, Mistral, OpenAi, Price};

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
    /// The model used unless another one is asked for.
    pub fn default_model(self) -> &'static str {
        match self {
            Self::Mistral => Mistral::DEFAULT_MODEL,
            Self::OpenAi => OpenAi::DEFAULT_MODEL,
            Self::Anthropic => Anthropic::DEFAULT_MODEL,
        }
    }

    /// Connects to the provider, with the API key from its environment
    /// variable. Without a `model`, the provider's default one is used.
    ///
    /// # Errors
    ///
    /// Returns [`LlmError::MissingApiKey`] if the key is missing.
    pub fn connect(self, model: Option<&str>) -> Result<Box<dyn Llm>, LlmError> {
        let model = model.unwrap_or(self.default_model());
        Ok(match self {
            Self::Mistral => Box::new(Mistral::from_env()?.with_model(model)),
            Self::OpenAi => Box::new(OpenAi::from_env()?.with_model(model)),
            Self::Anthropic => Box::new(Anthropic::from_env()?.with_model(model)),
        })
    }
}

/// Its name, as it is parsed.
impl fmt::Display for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Mistral => "mistral",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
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

/// Which model to use, and what it costs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Who runs the model.
    pub provider: Provider,
    /// The model.
    pub model: String,
    /// What it costs, if it is known.
    pub price: Option<Price>,
}

impl Settings {
    /// A model of a provider, at its [published](Price::of) price.
    pub fn new(provider: Provider, model: impl Into<String>) -> Self {
        let model = model.into();
        Self {
            provider,
            price: Price::of(provider, &model),
            model,
        }
    }

    /// Reads them from the environment:
    ///
    /// - `LLM_PROVIDER`: `mistral` (default), `openai` or `anthropic`;
    /// - `LLM_MODEL`: a model of this provider, instead of its default one;
    /// - `LLM_INPUT_PRICE` and `LLM_OUTPUT_PRICE`: dollars per million tokens,
    ///   instead of the published price.
    ///
    /// This does not read `.env` files: a program that wants to must load them
    /// first, as `examples/agent.rs` does.
    ///
    /// # Errors
    ///
    /// Returns [`LlmError::UnknownProvider`], [`LlmError::InvalidPrice`] or
    /// [`LlmError::IncompletePrice`].
    pub fn from_env() -> Result<Self, LlmError> {
        Self::from_variables(|name| std::env::var(name).ok())
    }

    fn from_variables(variable: impl Fn(&str) -> Option<String>) -> Result<Self, LlmError> {
        let variable = |name| variable(name).filter(|value| !value.is_empty());
        let provider = match variable("LLM_PROVIDER") {
            Some(name) => name.parse()?,
            None => Provider::default(),
        };
        let model = variable("LLM_MODEL").unwrap_or_else(|| provider.default_model().into());
        let mut settings = Self::new(provider, model);
        match (variable("LLM_INPUT_PRICE"), variable("LLM_OUTPUT_PRICE")) {
            (None, None) => {}
            (Some(input), Some(output)) => {
                settings.price = Some(Price::flat(rate(&input)?, rate(&output)?));
            }
            _ => return Err(LlmError::IncompletePrice),
        }
        Ok(settings)
    }

    /// Connects to the provider, see [`Provider::connect`].
    ///
    /// # Errors
    ///
    /// Returns [`LlmError::MissingApiKey`] if the key is missing.
    pub fn connect(&self) -> Result<Box<dyn Llm>, LlmError> {
        self.provider.connect(Some(&self.model))
    }
}

/// Connects to the provider described by the environment, see
/// [`Settings::from_env`]. `MISTRAL_API_KEY`, `OPENAI_API_KEY` or
/// `ANTHROPIC_API_KEY` is the provider's API key.
///
/// # Errors
///
/// Any error of [`Settings::from_env`], or [`LlmError::MissingApiKey`].
pub fn from_env() -> Result<Box<dyn Llm>, LlmError> {
    Settings::from_env()?.connect()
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

    #[test]
    fn price_can_be_set() {
        let with = |variables: &[(&str, &str)]| {
            Settings::from_variables(|name| {
                let found = variables.iter().find(|(known, _)| *known == name);
                found.map(|(_, value)| (*value).to_owned())
            })
        };
        let settings = with(&[("LLM_PROVIDER", "openai")]).unwrap();
        assert_eq!(settings.model, OpenAi::DEFAULT_MODEL);
        assert!(settings.price.is_some());

        let unknown = ("LLM_MODEL", "mine");
        assert_eq!(with(&[unknown]).unwrap().price, None);
        let (input, output) = (("LLM_INPUT_PRICE", "0.2"), ("LLM_OUTPUT_PRICE", "1"));
        let settings = with(&[unknown, input, output]).unwrap();
        assert_eq!(settings.price, Some(Price::flat(200, 1_000)));
        let error = with(&[unknown, input]).unwrap_err();
        assert!(matches!(error, LlmError::IncompletePrice));
    }
}
