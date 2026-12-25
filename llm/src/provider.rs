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
    /// All of them.
    pub const ALL: [Self; 3] = [Self::OpenAi, Self::Mistral, Self::Anthropic];

    /// The models worth choosing from, the cheapest first, each with a name for humans.
    /// Any other model can still be used by default. Their [price](Price::of) is known.
    pub fn models(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::OpenAi => &[
                ("gpt-6-luna", "GPT-6 Luna"),
                ("gpt-6.1-terra", "GPT-6.1 Terra"),
                ("gpt-6.2-sol", "GPT-6.2 Sol"),
                ("gpt-6.3-astra", "GPT-6.3 Astra"),
            ],
            Self::Mistral => &[
                ("mistral-small-latest", "Mistral Small 4"),
                ("mistral-5-flash", "Mistral 5 Flash"),
                ("mistral-large-4-0", "Mistral Large 4"),
            ],
            Self::Anthropic => &[
                ("claude-haiku-5-5", "Claude Haiku 5.5"),
                ("claude-sonnet-5-6", "Claude Sonnet 5.6"),
                ("claude-opus-5-6", "Claude Opus 5.6"),
                ("claude-fable-5-2", "Claude Fable 5.2"),
            ],
        }
    }

    /// The environment variable that holds its API key.
    pub fn key_variable(self) -> &'static str {
        match self {
            Self::Mistral => "MISTRAL_API_KEY",
            Self::OpenAi => "OPENAI_API_KEY",
            Self::Anthropic => "ANTHROPIC_API_KEY",
        }
    }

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

    /// Identifies the model among those of all providers, such as `openai/gpt-6-luna`.
    pub fn id(&self) -> String {
        format!("{}/{}", self.provider, self.model)
    }

    /// The name of the model for humans, or its identifier if it has none here.
    pub fn name(&self) -> &str {
        let mut models = self.provider.models().iter();
        let known = models.find(|(model, _)| *model == self.model);
        known.map_or(&self.model, |(_, name)| name)
    }

    /// The other models that can be used: those of the providers whose API key is in the
    /// environment.
    pub fn others(&self) -> Vec<Self> {
        self.others_with(|name| std::env::var(name).ok())
    }

    fn others_with(&self, variable: impl Fn(&str) -> Option<String>) -> Vec<Self> {
        let has_key = |provider: &Provider| {
            variable(provider.key_variable()).is_some_and(|key| !key.trim().is_empty())
        };
        let models = Provider::ALL.into_iter().filter(has_key).flat_map(|it| {
            let models = it.models().iter();
            models.map(move |(model, _)| Self::new(it, *model))
        });
        models.filter(|other| other.id() != self.id()).collect()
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

    #[test]
    fn models_of_providers_without_a_key_are_left_out() {
        let settings = Settings::new(Provider::OpenAi, "gpt-6-luna");
        assert_eq!(settings.name(), "GPT-6 Luna");
        assert_eq!(Settings::new(Provider::OpenAi, "mine").name(), "mine");
        let others = settings.others_with(|name| match name {
            "OPENAI_API_KEY" | "ANTHROPIC_API_KEY" => Some("key".into()),
            _ => Some(" ".into()),
        });
        let ids: Vec<_> = others.iter().map(Settings::id).collect();
        assert!(ids.contains(&"openai/gpt-6.2-sol".into()));
        assert!(ids.contains(&"anthropic/claude-sonnet-5-6".into()));
        assert!(!ids.contains(&settings.id()));
        assert!(!ids.iter().any(|id| id.starts_with("mistral/")));
        assert_eq!(ids.len(), 7);
    }
}
