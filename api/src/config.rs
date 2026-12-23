use std::net::SocketAddr;
use std::path::PathBuf;

use server::{AddressError, Secret, SecretError, local_address};
use thiserror::Error;

/// A token of 128 bits, written in hexadecimal.
const MIN_TOKEN: usize = 32;

/// Settings of the API.
#[derive(Debug, Clone)]
pub struct Config {
    /// Where to listen.
    pub address: SocketAddr,
    /// What clients must send to prove who they are.
    pub token: Secret,
    /// The SQLite database.
    pub database: PathBuf,
    /// The only directory whose files agents can access.
    pub workspace: PathBuf,
    /// The sites that agents can read without any approval.
    pub web_sites: Vec<String>,
}

/// Errors in the settings.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// `API_ADDRESS` is not a local address.
    #[error("API_ADDRESS is invalid: {0}")]
    Address(#[from] AddressError),
    /// `API_TOKEN` is missing or too short.
    #[error("API_TOKEN is invalid: {0}. Generate one with `openssl rand -hex 32`")]
    Token(#[from] SecretError),
}

impl Config {
    /// Reads the settings from environment variables:
    ///
    /// - `API_TOKEN`: required;
    /// - `API_ADDRESS`: `127.0.0.1:3000` by default;
    /// - `API_DATABASE`: `.le_collegue/api.db` by default;
    /// - `WORKSPACE_DIR`: `.le_collegue/workspace` by default;
    /// - `WEB_SITES`: domains separated by commas, none by default.
    ///
    /// # Errors
    ///
    /// Any [`ConfigError`].
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_variables(|name| std::env::var(name).ok())
    }

    fn from_variables(variable: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let or_default = |name, default: &str| {
            variable(name)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| default.into())
        };

        Ok(Self {
            address: local_address(&or_default("API_ADDRESS", "127.0.0.1:3000"))?,
            token: Secret::new(&or_default("API_TOKEN", ""), MIN_TOKEN)?,
            database: or_default("API_DATABASE", ".le_collegue/api.db").into(),
            workspace: or_default("WORKSPACE_DIR", ".le_collegue/workspace").into(),
            web_sites: or_default("WEB_SITES", "")
                .split(',')
                .map(|site| site.trim().to_owned())
                .filter(|site| !site.is_empty())
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The settings with only a token, and this variable.
    fn with(name: &str, value: &str) -> Result<Config, ConfigError> {
        Config::from_variables(|variable| match variable {
            _ if variable == name => Some(value.into()),
            "API_TOKEN" => Some("0123456789abcdef0123456789abcdef".into()),
            _ => None,
        })
    }

    #[test]
    fn everything_has_a_default() {
        let config = with("API_ADDRESS", "").unwrap();
        assert_eq!(config.address.to_string(), "127.0.0.1:3000");
        assert_eq!(config.database, PathBuf::from(".le_collegue/api.db"));
        assert_eq!(config.workspace, PathBuf::from(".le_collegue/workspace"));
        assert!(config.web_sites.is_empty());
    }

    #[test]
    fn web_sites_are_separated_by_commas() {
        let config = with("WEB_SITES", "a.com, b.org,");
        assert_eq!(config.unwrap().web_sites, ["a.com", "b.org"]);
    }

    #[test]
    fn address_must_be_local() {
        assert!(matches!(
            with("API_ADDRESS", "0.0.0.0:80"),
            Err(ConfigError::Address(AddressError::Public(_)))
        ));
    }

    #[test]
    fn token_is_required() {
        for token in ["", "too short"] {
            assert!(matches!(
                with("API_TOKEN", token),
                Err(ConfigError::Token(_))
            ));
        }
    }
}
