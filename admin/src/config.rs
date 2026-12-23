use std::net::SocketAddr;
use std::path::PathBuf;

use server::{AddressError, Secret, SecretError, connect_address, listen_address};
use thiserror::Error;

const MIN_PASSWORD: usize = 12;

/// Settings of the administration app.
#[derive(Debug, Clone)]
pub struct Config {
    /// Where to listen.
    pub address: SocketAddr,
    /// The domain of the app, besides the local addresses. It must be encrypted
    /// by a proxy.
    pub host: Option<String>,
    /// What opens a session.
    pub password: Secret,
    /// Directory of the built web app.
    pub web: PathBuf,
    /// Where the API listens.
    pub api_address: SocketAddr,
    /// The token of the API.
    pub api_token: Secret,
}

/// Errors in the settings.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// An address is not local. The one of the API must be too, as the token is
    /// sent to it without encryption.
    #[error("{0} is invalid: {1}")]
    Address(&'static str, #[source] AddressError),
    /// `ADMIN_PASSWORD` is missing or too short.
    #[error("ADMIN_PASSWORD is invalid: {0}")]
    Password(#[source] SecretError),
    /// `API_TOKEN` is missing.
    #[error("API_TOKEN is missing: it must be the same as the one of the API")]
    Token,
}

impl Config {
    /// Reads the settings from environment variables:
    ///
    /// - `ADMIN_PASSWORD`: required, at least 12 characters;
    /// - `ADMIN_ADDRESS`: `127.0.0.1:4000` by default;
    /// - `ALLOW_PUBLIC_ADDRESS`: `true` to listen elsewhere than on this machine,
    ///   see [`listen_address`];
    /// - `ADMIN_HOST`: the domain of the app if it has one, without `https://`;
    /// - `ADMIN_WEB_DIR`: `admin/web/dist` by default;
    /// - `API_TOKEN` and `API_ADDRESS`: same as the API.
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
        let allow_public = or_default("ALLOW_PUBLIC_ADDRESS", "") == "true";
        let address = listen_address(&or_default("ADMIN_ADDRESS", "127.0.0.1:4000"), allow_public);
        let api_address = connect_address(&or_default("API_ADDRESS", "127.0.0.1:3000"));
        let host = or_default("ADMIN_HOST", "").to_ascii_lowercase();

        Ok(Self {
            address: address.map_err(|error| ConfigError::Address("ADMIN_ADDRESS", error))?,
            host: (!host.is_empty()).then_some(host),
            password: Secret::new(&or_default("ADMIN_PASSWORD", ""), MIN_PASSWORD)
                .map_err(ConfigError::Password)?,
            web: or_default("ADMIN_WEB_DIR", "admin/web/dist").into(),
            api_address: api_address.map_err(|error| ConfigError::Address("API_ADDRESS", error))?,
            api_token: Secret::new(&or_default("API_TOKEN", ""), 1)
                .map_err(|_| ConfigError::Token)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(name: &str, value: &str) -> Result<Config, ConfigError> {
        Config::from_variables(|variable| match variable {
            _ if variable == name => Some(value.into()),
            "ADMIN_PASSWORD" => Some("long enough password".into()),
            "API_TOKEN" => Some("token".into()),
            _ => None,
        })
    }

    #[test]
    fn only_secrets_are_required() {
        let config = with("", "").unwrap();
        assert_eq!(config.address.to_string(), "127.0.0.1:4000");
        assert_eq!(config.api_address.to_string(), "127.0.0.1:3000");

        for password in ["", "short"] {
            assert!(matches!(
                with("ADMIN_PASSWORD", password),
                Err(ConfigError::Password(_))
            ));
        }
        assert!(matches!(with("API_TOKEN", ""), Err(ConfigError::Token)));
    }

    #[test]
    fn both_addresses_must_be_local() {
        for name in ["ADMIN_ADDRESS", "API_ADDRESS"] {
            assert!(matches!(
                with(name, "192.168.1.2:80"),
                Err(ConfigError::Address(found, _)) if found == name
            ));
        }
    }
}
