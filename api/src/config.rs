use std::net::{AddrParseError, SocketAddr};
use std::path::PathBuf;

use thiserror::Error;

/// Settings of the API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Where to listen.
    pub address: SocketAddr,
    /// The SQLite database.
    pub database: PathBuf,
}

/// Errors in the settings.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// `API_ADDRESS` is not an address and a port.
    #[error("API_ADDRESS is invalid (expected e.g. 127.0.0.1:3000): {0}")]
    InvalidAddress(#[from] AddrParseError),
    /// `API_ADDRESS` would expose the API to other machines.
    #[error("API_ADDRESS must be local, as the API has no authentication: {0}")]
    PublicAddress(SocketAddr),
}

impl Config {
    /// Reads the settings from environment variables:
    ///
    /// - `API_ADDRESS`: `127.0.0.1:3000` by default;
    /// - `API_DATABASE`: `.le_collegue/api.db` by default.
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

        let address: SocketAddr = or_default("API_ADDRESS", "127.0.0.1:3000").parse()?;
        if !address.ip().is_loopback() {
            return Err(ConfigError::PublicAddress(address));
        }
        Ok(Self {
            address,
            database: or_default("API_DATABASE", ".le_collegue/api.db").into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_address(address: &str) -> Result<Config, ConfigError> {
        Config::from_variables(|name| (name == "API_ADDRESS").then(|| address.into()))
    }

    #[test]
    fn everything_has_a_default() {
        let config = Config::from_variables(|_| None).unwrap();
        assert_eq!(config.address.to_string(), "127.0.0.1:3000");
        assert_eq!(config.database, PathBuf::from(".le_collegue/api.db"));
        assert_eq!(with_address("").unwrap(), config);
    }

    #[test]
    fn only_local_addresses_are_accepted() {
        assert!(with_address("127.0.0.1:80").is_ok());
        assert!(with_address("[::1]:80").is_ok());
        for address in ["0.0.0.0:80", "192.168.1.2:80", "[::]:80"] {
            assert!(
                matches!(with_address(address), Err(ConfigError::PublicAddress(_))),
                "{address}"
            );
        }
        assert!(matches!(
            with_address("localhost"),
            Err(ConfigError::InvalidAddress(_))
        ));
    }
}
