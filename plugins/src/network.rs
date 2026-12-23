use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::Value;
use url::{Host, Url};

use crate::google::{Key, Tokens};
use crate::i18n::problem;
use crate::{Answer, Manifest, Problem};

/// Longer than what plugins wait for.
const TIMEOUT: Duration = Duration::from_secs(45);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Size of the biggest answer, in bytes.
const MAX_SIZE: u64 = 4 * 1024 * 1024;

/// Reaches sites on behalf of plugins.
#[derive(Clone)]
pub struct Network {
    agent: ureq::Agent,
    tokens: Tokens,
}

impl Default for Network {
    fn default() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .http_status_as_error(false)
            .https_only(true)
            // Both could send secrets elsewhere.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .proxy(None)
            .build();
        Self {
            agent: config.into(),
            tokens: Tokens::default(),
        }
    }
}

impl Network {
    /// Does [`Host::post`](crate::Host::post) for a plugin with these settings, or
    /// [`Host::get`](crate::Host::get) without a body.
    ///
    /// # Errors
    ///
    /// If the plugin can't reach this address, or nobody answers.
    pub fn ask(
        &self,
        manifest: &Manifest,
        settings: &BTreeMap<String, String>,
        url: &str,
        body: Option<&Value>,
    ) -> Result<Answer, Problem> {
        let (host, url) = address(manifest, settings, url)?;
        let google = manifest.google.as_ref();
        let access = google.map(|google| (key(settings, &google.key), &google.scope));
        let token = access
            .map(|(key, scope)| self.tokens.get(&self.agent, key, scope))
            .transpose()?
            .map(|token| format!("Bearer {token}"));

        // The details may hold the address, and so a secret.
        let mut response = match body {
            Some(body) => {
                let mut request = self.agent.post(url.as_str());
                if let Some(token) = token {
                    request = request.header("authorization", token);
                }
                request.send_json(body)
            }
            None => {
                let mut request = self.agent.get(url.as_str());
                if let Some(token) = token {
                    request = request.header("authorization", token);
                }
                request.call()
            }
        }
        .map_err(|_| problem!("error-no-answer", host = host.as_str()))?;
        if let Some((key, scope)) = access.filter(|_| response.status().as_u16() == 401) {
            self.tokens.forget(key, scope);
        }
        Ok(Answer {
            status: response.status().as_u16(),
            body: response
                .body_mut()
                .with_config()
                .limit(MAX_SIZE)
                .read_json()
                .unwrap_or_default(),
        })
    }

    /// Does [`Host::account`](crate::Host::account).
    ///
    /// # Errors
    ///
    /// If there is no valid key.
    pub fn account(
        manifest: &Manifest,
        settings: &BTreeMap<String, String>,
    ) -> Result<String, Problem> {
        let name = manifest.google.as_ref().map_or("", |google| &google.key);
        Ok(Key::parse(key(settings, name))?.client_email)
    }
}

fn key<'a>(settings: &'a BTreeMap<String, String>, name: &str) -> &'a str {
    settings.get(name).map_or("", String::as_str)
}

/// Checks an address, then fills it in. Returns its host too.
fn address(
    manifest: &Manifest,
    settings: &BTreeMap<String, String>,
    url: &str,
) -> Result<(String, Url), Problem> {
    let allowed = |url: &Url| {
        let Some(Host::Domain(host)) = url.host() else {
            return None;
        };
        let is_allowed = url.scheme() == "https"
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && manifest.hosts.iter().any(|allowed| allowed == host);
        is_allowed.then(|| host.to_owned())
    };

    let mut filled = url.to_owned();
    for (key, value) in settings {
        filled = filled.replace(&format!("{{{key}}}"), &encoded(value));
    }
    let filled = Url::parse(&filled).map_err(|_| problem!("error-invalid-address"))?;
    // Settings must not change the site.
    let host = Url::parse(url).ok().as_ref().and_then(allowed);
    match (host, allowed(&filled)) {
        (Some(before), Some(after)) if before == after => Ok((after, filled)),
        _ => Err(problem!(
            "error-forbidden-address",
            plugin = manifest.name.as_str()
        )),
    }
}

/// Escapes what has a meaning in an address.
fn encoded(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'~' | b':' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::{Plugin, Telegram};

    fn address(url: &str, token: &str) -> Result<String, String> {
        let settings = [("token".to_owned(), token.to_owned())].into();
        super::address(&Telegram.manifest(), &settings, url)
            .map(|(_, url)| url.into())
            .map_err(|error| error.to_string())
    }

    #[test]
    fn settings_are_filled_in() {
        let url = "https://api.telegram.org/bot{token}/getMe";
        assert_eq!(
            address(url, "12:aB-c_").unwrap(),
            "https://api.telegram.org/bot12:aB-c_/getMe"
        );
        assert_eq!(
            address(url, "../a?b#c@d").unwrap(),
            "https://api.telegram.org/bot%2E%2E%2Fa%3Fb%23c%40d/getMe"
        );
    }

    #[test]
    fn only_announced_sites_are_reachable() {
        for url in [
            "http://api.telegram.org/",
            "https://evil.com/{token}",
            "https://api.telegram.org.evil.com/",
            "https://api.telegram.org@evil.com/",
            "https://api.telegram.org:8443/",
            "https://a:b@api.telegram.org/",
            "https://127.0.0.1/",
            "https://{token}/",
            "nonsense",
        ] {
            let error = address(url, "api.telegram.org").unwrap_err();
            assert!(!error.contains("evil"), "{url}");
        }
    }
}
