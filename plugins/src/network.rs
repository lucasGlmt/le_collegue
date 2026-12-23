use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::Value;
use url::{Host, Url};

use crate::i18n::problem;
use crate::{Answer, Manifest, Problem};

/// Longer than what plugins wait for.
const TIMEOUT: Duration = Duration::from_secs(45);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Size of the biggest answer, in bytes.
const MAX_SIZE: u64 = 4 * 1024 * 1024;

/// Reaches sites on behalf of plugins.
#[derive(Debug, Clone)]
pub struct Network(ureq::Agent);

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
        Self(config.into())
    }
}

impl Network {
    /// Does [`Host::post`](crate::Host::post) for a plugin with these settings.
    ///
    /// # Errors
    ///
    /// If the plugin can't reach this address, or nobody answers.
    pub fn post(
        &self,
        manifest: &Manifest,
        settings: &BTreeMap<String, String>,
        url: &str,
        body: &Value,
    ) -> Result<Answer, Problem> {
        let (host, url) = address(manifest, settings, url)?;
        // The details may hold the address, and so a secret.
        let mut response = self
            .0
            .post(url.as_str())
            .send_json(body)
            .map_err(|_| problem!("error-no-answer", host = host.as_str()))?;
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
