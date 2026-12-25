use crate::{LlmError, Provider};

/// What a request consumed, in tokens. Each one is counted once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Read by the model, at the full price.
    pub input: u64,
    /// Read from the provider's cache, usually for less.
    pub cached_input: u64,
    /// Read, and written to the provider's cache, sometimes for more.
    pub cache_writes: u64,
    /// Written by the model, its reasoning included.
    pub output: u64,
}

/// Prices of a token, in billionths of a dollar: so many thousandths of a dollar
/// per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rates {
    /// See [`Usage::input`].
    pub input: u64,
    /// See [`Usage::cached_input`].
    pub cached_input: u64,
    /// See [`Usage::cache_writes`].
    pub cache_writes: u64,
    /// See [`Usage::output`].
    pub output: u64,
}

/// The price of a model, taxes excluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Price {
    /// Those of most requests.
    pub rates: Rates,
    /// Those of requests that read more than so many tokens, if they differ.
    pub long: Option<(u64, Rates)>,
}

impl Price {
    /// The same price whatever the request, the cache being ignored. In
    /// thousandths of a dollar per million tokens.
    pub fn flat(input: u64, output: u64) -> Self {
        let rates = Rates {
            input,
            cached_input: input,
            cache_writes: input,
            output,
        };
        Self { rates, long: None }
    }

    /// The published price of a model, if it is known here.
    ///
    /// Providers may change them: these were checked in December 2026 on
    /// <https://developers.openai.com/api/docs/pricing>,
    /// <https://docs.mistral.ai/inference/pricing> and
    /// <https://platform.claude.com/docs/en/about-claude/pricing>.
    pub fn of(provider: Provider, model: &str) -> Option<Self> {
        match provider {
            Provider::OpenAi => {
                let (input, cached_input, output) = match model {
                    "gpt-6.3-astra" | "gpt-6.2-astra" => (8_000, 400, 40_000),
                    "gpt-6-astra" => (10_000, 1_000, 50_000),
                    "gpt-6.2-sol" | "gpt-6.1-sol" => (2_000, 100, 10_000),
                    "gpt-6-sol" => (2_000, 200, 10_000),
                    "gpt-6.1-terra" => (1_000, 50, 5_000),
                    "gpt-6-luna" => (100, 10, 500),
                    _ => return None,
                };
                let rates = Rates {
                    input,
                    cached_input,
                    cache_writes: input * 5 / 4,
                    output,
                };
                let long = Rates {
                    input: input * 2,
                    cached_input: cached_input * 2,
                    cache_writes: rates.cache_writes * 2,
                    output: output * 3 / 2,
                };
                Some(Self {
                    rates,
                    long: Some((272_000, long)),
                })
            }
            Provider::Mistral => match model {
                "mistral-small-latest" | "mistral-small-2603" | "mistral-small-4-0-26-03" => {
                    Some(Self::flat(150, 600))
                }
                "mistral-5-flash" | "mistral-5-0-flash" => {
                    let mut price = Self::flat(210, 600);
                    price.rates.cached_input = 25;
                    Some(price)
                }
                "mistral-large" | "mistral-large-4-0" => {
                    let mut price = Self::flat(700, 2_100);
                    price.rates.cached_input = 70;
                    Some(price)
                }
                _ => None,
            },
            // Its cache is only used on demand, which this crate never does.
            Provider::Anthropic => match model {
                "claude-haiku-5-5" => Some(Self {
                    long: Some((100_000, Self::flat(500, 2_500).rates)),
                    ..Self::flat(100, 500)
                }),
                "claude-sonnet-5-6" | "claude-sonnet-5-5" => Some(Self::flat(2_000, 10_000)),
                "claude-fable-5-2" => Some(Self::flat(8_000, 40_000)),
                "claude-opus-5-6" | "claude-opus-5-5" => Some(Self::flat(4_000, 20_000)),
                _ => None,
            },
        }
    }

    /// What a request costs, in billionths of a dollar.
    pub fn cost(&self, usage: Usage) -> u64 {
        let read = usage.input + usage.cached_input + usage.cache_writes;
        let rates = match self.long {
            Some((threshold, rates)) if read > threshold => rates,
            _ => self.rates,
        };
        [
            (usage.input, rates.input),
            (usage.cached_input, rates.cached_input),
            (usage.cache_writes, rates.cache_writes),
            (usage.output, rates.output),
        ]
        .iter()
        .fold(0, |total: u64, (tokens, rate)| {
            total.saturating_add(tokens.saturating_mul(*rate))
        })
    }
}

/// Reads dollars per million tokens, such as `0.15`.
pub(crate) fn rate(text: &str) -> Result<u64, LlmError> {
    let invalid = || LlmError::InvalidPrice(text.into());
    let dollars: f64 = text.trim().parse().map_err(|_| invalid())?;
    if !(0.0..=1_000_000.0).contains(&dollars) {
        return Err(invalid());
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // In range.
    Ok((dollars * 1_000.0).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cost_depends_on_each_kind_of_token() {
        let price = Price::of(Provider::OpenAi, "gpt-6-luna").unwrap();
        let million = |usage| price.cost(usage) / 1_000_000;
        // In thousandths of a dollar, by tenths of a million tokens.
        let usage = Usage {
            input: 100_000,
            output: 100_000,
            ..Usage::default()
        };
        assert_eq!(million(usage), 10 + 50);
        let usage = Usage {
            cached_input: 100_000,
            cache_writes: 100_000,
            ..Usage::default()
        };
        assert_eq!(price.cost(usage), 1_000_000 + 12_500_000);
    }

    #[test]
    fn long_requests_cost_more() {
        for (provider, model) in [
            (Provider::OpenAi, "gpt-6-luna"),
            (Provider::Anthropic, "claude-haiku-5-5"),
        ] {
            let price = Price::of(provider, model).unwrap();
            let threshold = price.long.unwrap().0;
            let cost = |input| {
                price.cost(Usage {
                    input,
                    ..Usage::default()
                })
            };
            assert!(cost(threshold + 1) > 19 * cost(threshold) / 10, "{model}");
        }
    }

    #[test]
    fn default_models_have_a_price() {
        for provider in [Provider::Mistral, Provider::OpenAi, Provider::Anthropic] {
            assert!(Price::of(provider, provider.default_model()).is_some());
            for (model, _) in provider.models() {
                assert!(Price::of(provider, model).is_some(), "{model}");
            }
        }
        assert_eq!(Price::of(Provider::OpenAi, "gpt-7"), None);
    }

    #[test]
    fn rates_are_read_in_dollars() {
        assert_eq!(rate("0.15").unwrap(), 150);
        assert_eq!(rate("2").unwrap(), 2_000);
        for invalid in ["", "free", "-1", "NaN", "inf"] {
            assert!(rate(invalid).is_err(), "{invalid}");
        }
    }
}
