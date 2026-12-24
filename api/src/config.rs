use std::net::SocketAddr;
use std::path::PathBuf;

use server::{AddressError, Secret, SecretError, listen_address};
use skills::mail::Account;
use thiserror::Error;

/// A token of 128 bits, written in hexadecimal.
const MIN_TOKEN: usize = 32;

/// Settings of the API.
#[derive(Debug, Clone)]
pub struct Config {
    /// Where to listen.
    pub address: SocketAddr,
    /// The domain through which it is reached, besides local names.
    pub host: Option<String>,
    /// What clients must send to prove who they are.
    pub token: Secret,
    /// The SQLite database.
    pub database: PathBuf,
    /// The only directory whose files agents can access.
    pub workspace: PathBuf,
    /// The sites that agents can read without any approval.
    pub web_sites: Vec<String>,
    /// The mail account of the agents, if they have one.
    pub mail: Option<Account>,
}

/// Errors in the settings.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// `API_ADDRESS` is not a local address.
    #[error("API_ADDRESS is invalid: {0}")]
    Address(#[from] AddressError),
    /// `API_HOST` is not a domain.
    #[error("API_HOST must be a domain such as collegue.example.com, without https://")]
    Host,
    /// `API_TOKEN` is missing or too short.
    #[error("API_TOKEN is invalid: {0}. Generate one with `openssl rand -hex 32`")]
    Token(#[from] SecretError),
    /// Only a part of the mail account is set.
    #[error("{0} is needed too for agents to use mails")]
    Mail(&'static str),
}

impl Config {
    /// Reads the settings from environment variables:
    ///
    /// - `API_TOKEN`: required;
    /// - `API_ADDRESS`: `127.0.0.1:3000` by default;
    /// - `ALLOW_PUBLIC_ADDRESS`: `true` to listen elsewhere than on this machine,
    ///   see [`listen_address`];
    /// - `API_HOST`: the domain of the proxy that encrypts, none by default;
    /// - `API_DATABASE`: `.le_collegue/api.db` by default;
    /// - `WORKSPACE_DIR`: `.le_collegue/workspace` by default;
    /// - `WEB_SITES`: domains separated by commas, none by default;
    /// - `MAIL_ADDRESS`, `MAIL_PASSWORD`, `MAIL_IMAP` and `MAIL_SMTP`: all or
    ///   none, and `MAIL_USER`, the address by default. See [`Account`].
    ///   Only used the first time, see [`serve`](crate::serve).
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

        Ok(Self {
            address: listen_address(&or_default("API_ADDRESS", "127.0.0.1:3000"), allow_public)?,
            host: host(&or_default("API_HOST", ""))?,
            token: Secret::new(&or_default("API_TOKEN", ""), MIN_TOKEN)?,
            database: or_default("API_DATABASE", ".le_collegue/api.db").into(),
            workspace: or_default("WORKSPACE_DIR", ".le_collegue/workspace").into(),
            web_sites: or_default("WEB_SITES", "")
                .split(',')
                .map(|site| site.trim().to_owned())
                .filter(|site| !site.is_empty())
                .collect(),
            mail: mail(&variable)?,
        })
    }
}

/// A domain, in lowercase as when compared to the one of requests.
fn host(host: &str) -> Result<Option<String>, ConfigError> {
    let is_domain = |character: char| character.is_ascii_alphanumeric() || "-.".contains(character);
    if host.chars().all(is_domain) {
        Ok((!host.is_empty()).then(|| host.to_ascii_lowercase()))
    } else {
        Err(ConfigError::Host)
    }
}

/// The mail account, unless nothing is set.
fn mail(variable: impl Fn(&str) -> Option<String>) -> Result<Option<Account>, ConfigError> {
    const REQUIRED: [&str; 4] = ["MAIL_ADDRESS", "MAIL_PASSWORD", "MAIL_IMAP", "MAIL_SMTP"];

    let set = |name| variable(name).filter(|value| !value.is_empty());
    if REQUIRED.iter().all(|name| set(name).is_none()) {
        return Ok(None);
    }
    let required = |name| set(name).ok_or(ConfigError::Mail(name));
    let [address, password, imap, smtp] = REQUIRED.map(required);
    let address = address?;
    Ok(Some(Account {
        user: set("MAIL_USER").unwrap_or_else(|| address.clone()),
        address,
        password: password?,
        imap: imap?,
        smtp: smtp?,
    }))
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
        assert_eq!(config.mail, None);
    }

    #[test]
    fn web_sites_are_separated_by_commas() {
        let config = with("WEB_SITES", "a.com, b.org,");
        assert_eq!(config.unwrap().web_sites, ["a.com", "b.org"]);
    }

    #[test]
    fn mail_account_is_complete_or_absent() {
        let mail_with = |missing: &str| {
            mail(|name| (name != missing && name != "MAIL_USER").then(|| format!("<{name}>")))
        };
        let account = mail_with("").unwrap().unwrap();
        assert_eq!(account.address, "<MAIL_ADDRESS>");
        assert_eq!(account.user, "<MAIL_ADDRESS>");
        assert_eq!(account.imap, "<MAIL_IMAP>");
        for missing in ["MAIL_ADDRESS", "MAIL_PASSWORD", "MAIL_IMAP", "MAIL_SMTP"] {
            let error = mail_with(missing).unwrap_err();
            assert!(matches!(error, ConfigError::Mail(name) if name == missing));
        }
    }

    #[test]
    fn host_is_a_domain() {
        let host = |host| with("API_HOST", host).map(|config| config.host);
        assert_eq!(host("").unwrap(), None);
        assert_eq!(host("Ada.example.com").unwrap().unwrap(), "ada.example.com");
        for invalid in ["https://a.com", "a.com:443", "a.com/", "a.com,b.com"] {
            assert!(matches!(host(invalid), Err(ConfigError::Host)), "{invalid}");
        }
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
