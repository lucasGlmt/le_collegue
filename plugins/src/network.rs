use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::time::Duration;

use serde_json::Value;
use url::{Host, Url};
use uuid::Uuid;

use crate::google::{Key, Tokens};
use crate::i18n::problem;
use crate::{Answer, File, Manifest, Problem, Reply, Request};

/// Longer than what plugins wait for.
const TIMEOUT: Duration = Duration::from_secs(45);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Size of the biggest answer, in bytes.
const MAX_SIZE: u64 = 4 * 1024 * 1024;

/// What is sent with a request.
#[derive(Debug, Clone, Copy)]
pub enum Body<'a> {
    /// JSON.
    Json(&'a Value),
    /// JSON, to change only some values of what is there.
    Patch(&'a Value),
    /// The fields of a form, then its file.
    Form(&'a [(&'a str, &'a str)], &'a File<'a>),
}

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
    /// Does [`Host::post`](crate::Host::post), [`Host::patch`](crate::Host::patch) or
    /// [`Host::upload`](crate::Host::upload)
    /// for a plugin with these settings, or [`Host::get`](crate::Host::get) without a body.
    ///
    /// # Errors
    ///
    /// If the plugin can't reach this address, or nobody answers.
    pub fn ask(
        &self,
        manifest: &Manifest,
        settings: &BTreeMap<String, String>,
        url: &str,
        body: Option<Body<'_>>,
    ) -> Result<Answer, Problem> {
        let (host, url) = address(manifest, settings, url)?;
        let google = manifest.google.as_ref();
        let access = google.map(|google| (key(settings, &google.key), &google.scope));
        let token = access
            .map(|(key, scope)| self.tokens.get(&self.agent, key, scope))
            .transpose()?
            .map(|token| ("authorization".to_owned(), format!("Bearer {token}")));
        let headers: Vec<_> = headers(manifest, settings).chain(token).collect();

        // Only for the site that the human chose.
        let is_plain = url.scheme() == "http";
        // The details may hold the address, and so a secret.
        let mut response = match body {
            Some(body) => {
                let request = match body {
                    Body::Patch(_) => self.agent.patch(url.as_str()),
                    _ => self.agent.post(url.as_str()),
                };
                let mut request = request.config().https_only(!is_plain).build();
                for (name, value) in headers {
                    request = request.header(name, value);
                }
                match body {
                    Body::Json(body) | Body::Patch(body) => request.send_json(body),
                    Body::Form(fields, file) => {
                        let boundary = Uuid::new_v4().simple().to_string();
                        let kind = format!("multipart/form-data; boundary={boundary}");
                        let content = form(fields, file, &boundary);
                        request.header("content-type", kind).send(&content)
                    }
                }
            }
            None => {
                let request = self.agent.get(url.as_str());
                let mut request = request.config().https_only(!is_plain).build();
                for (name, value) in headers {
                    request = request.header(name, value);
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

    /// Does [`Host::exchange`](crate::Host::exchange).
    ///
    /// # Errors
    ///
    /// Same as [`ask`](Self::ask).
    pub fn exchange(
        &self,
        manifest: &Manifest,
        settings: &BTreeMap<String, String>,
        request: &Request<'_>,
    ) -> Result<Reply, Problem> {
        let (host, url) = address(manifest, settings, request.url)?;
        let own = request.headers.iter();
        let own = own.map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
        let headers: Vec<_> = headers(manifest, settings).chain(own).collect();
        let is_plain = url.scheme() == "http";
        let answered = match request.body {
            Some(body) => {
                let sent = self.agent.post(url.as_str()).config();
                let sent = sent.https_only(!is_plain);
                let mut sent = sent.timeout_global(Some(request.timeout)).build();
                for (name, value) in headers {
                    sent = sent.header(name, value);
                }
                sent.send_json(body)
            }
            None => {
                let sent = self.agent.delete(url.as_str()).config();
                let sent = sent.https_only(!is_plain);
                let mut sent = sent.timeout_global(Some(request.timeout)).build();
                for (name, value) in headers {
                    sent = sent.header(name, value);
                }
                sent.call()
            }
        };
        let no_answer = || problem!("error-no-answer", host = host.as_str());
        // The details may hold the address, and so a secret.
        let mut response = answered.map_err(|_| no_answer())?;
        let header = |name| response.headers().get(name)?.to_str().ok();
        let session = header("mcp-session-id").map(str::to_owned);
        let is_stream =
            header("content-type").is_some_and(|kind| kind.starts_with("text/event-stream"));
        let reader = response.body_mut().as_reader().take(MAX_SIZE);
        let id = request.body.map_or(&Value::Null, |body| &body["id"]);
        let body = match is_stream {
            // Nothing is awaited.
            true if id.is_null() => Value::Null,
            // An answer that never comes must not look like an empty one.
            true => event(BufReader::new(reader), id).ok_or_else(no_answer)?,
            false => serde_json::from_reader(reader).unwrap_or_default(),
        };
        Ok(Reply {
            status: response.status().as_u16(),
            body,
            session,
        })
    }

    /// Does [`Host::end`](crate::Host::end).
    ///
    /// # Errors
    ///
    /// Same as [`ask`](Self::ask).
    pub fn end(
        &self,
        manifest: &Manifest,
        settings: &BTreeMap<String, String>,
        url: &str,
        size: usize,
    ) -> Result<Answer, Problem> {
        let (host, url) = address(manifest, settings, url)?;
        let mut request = self.agent.get(url.as_str());
        for (name, value) in headers(manifest, settings) {
            request = request.header(name, value);
        }
        // The details may hold the address, and so a secret.
        let no_answer = |host: &str| problem!("error-no-answer", host = host);
        let mut response = request.call().map_err(|_| no_answer(&host))?;
        let mut host = host;
        if response.status().is_redirection()
            && let Some(location) = response.headers().get("location")
        {
            let next = location.to_str().ok();
            let next = next.and_then(|next| download(manifest, next));
            let (site, next) = next.ok_or_else(|| {
                problem!("error-forbidden-address", plugin = manifest.name.as_str())
            })?;
            let answer = self.agent.get(next.as_str()).call();
            response = answer.map_err(|_| no_answer(&site))?;
            host = site;
        }
        let status = response.status().as_u16();
        let reader = response.body_mut().as_reader();
        let body = match status {
            200 => {
                let text = ending(reader, size).map_err(|_| no_answer(&host))?;
                Value::String(String::from_utf8_lossy(&text).into_owned())
            }
            _ => serde_json::from_reader(reader.take(MAX_SIZE)).unwrap_or_default(),
        };
        Ok(Answer { status, body })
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

/// The last bytes of something, as many as `size`.
fn ending(mut reader: impl Read, size: usize) -> std::io::Result<Vec<u8>> {
    let mut end = Vec::new();
    // What is too old is dropped from time to time, not at each step.
    while (&mut reader).take(MAX_SIZE).read_to_end(&mut end)? > 0 {
        end.drain(..end.len().saturating_sub(size));
    }
    Ok(end)
}

/// Checks where a site sends to download something. Returns its host too.
fn download(manifest: &Manifest, url: &str) -> Option<(String, Url)> {
    let url = Url::parse(url).ok()?;
    let Some(Host::Domain(host)) = url.host() else {
        return None;
    };
    let is_allowed = url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && manifest.downloads.iter().any(|end| host.ends_with(end));
    is_allowed.then(|| (host.to_owned(), url.clone()))
}

/// Waits for the answer to a request of JSON-RPC among events. The stream may stay open
/// after it.
fn event(reader: impl BufRead, id: &Value) -> Option<Value> {
    let mut data = String::new();
    for line in reader.lines() {
        let line = line.ok()?;
        if let Some(part) = line.strip_prefix("data:") {
            data.push_str(part.strip_prefix(' ').unwrap_or(part));
            data.push('\n');
        } else if line.is_empty() {
            let message: Value = serde_json::from_str(&data).unwrap_or_default();
            // Servers can ask things too, with their own ids.
            if message["id"] == *id && message.get("method").is_none() {
                return Some(message);
            }
            data.clear();
        }
    }
    None
}

/// Writes a form. The boundary must not be in what it holds.
fn form(fields: &[(&str, &str)], file: &File<'_>, boundary: &str) -> Vec<u8> {
    let mut form = String::new();
    for (name, value) in fields {
        form.push_str(&format!(
            "--{boundary}\r\ncontent-disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        ));
    }
    let File {
        field, name, kind, ..
    } = file;
    // It must not end the header.
    let name = name.replace(|c: char| c == '"' || c == '\\' || c.is_control(), "_");
    form.push_str(&format!(
        "--{boundary}\r\ncontent-disposition: form-data; name=\"{field}\"; \
         filename=\"{name}\"\r\ncontent-type: {kind}\r\n\r\n"
    ));
    let mut form = form.into_bytes();
    form.extend_from_slice(&file.content);
    form.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    form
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
    if let Some(site) = &manifest.site
        && url == format!("{{{site}}}")
    {
        return checked(key(settings, site));
    }
    if let Some(site) = &manifest.site
        && let Some(path) = url.strip_prefix(&format!("{{{site}}}/"))
    {
        return chosen(key(settings, site), &fill(path, settings));
    }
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

    let filled = Url::parse(&fill(url, settings)).map_err(|_| problem!("error-invalid-address"))?;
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

fn fill(url: &str, settings: &BTreeMap<String, String>) -> String {
    replace(url, settings, encoded)
}

/// The headers of a plugin, filled in. Those that need a missing setting are left out.
fn headers<'a>(
    manifest: &'a Manifest,
    settings: &'a BTreeMap<String, String>,
) -> impl Iterator<Item = (String, String)> + 'a {
    let is_missing = |value: &str| {
        let mut all = manifest.settings.iter();
        all.any(|s| !settings.contains_key(&s.key) && value.contains(&format!("{{{}}}", s.key)))
    };
    let filled = manifest.headers.iter();
    let filled = filled.filter(move |(_, value)| !is_missing(value));
    filled.map(|(name, value)| {
        let value = replace(value, settings, str::to_owned);
        (name.clone(), value)
    })
}

fn replace(
    text: &str,
    settings: &BTreeMap<String, String>,
    write: impl Fn(&str) -> String,
) -> String {
    let mut filled = text.to_owned();
    for (key, value) in settings {
        filled = filled.replace(&format!("{{{key}}}"), &write(value));
    }
    filled
}

/// The address of the site that the human chose. Returns its host too.
fn checked(site: &str) -> Result<(String, Url), Problem> {
    let invalid = || problem!("error-invalid-address");
    let site = Url::parse(site).map_err(|_| invalid())?;
    let is_valid = matches!(site.scheme(), "http" | "https")
        && site.username().is_empty()
        && site.password().is_none()
        && site.query().is_none()
        && site.fragment().is_none();
    let host = site.host_str().filter(|_| is_valid).ok_or_else(invalid)?;
    Ok((host.to_owned(), site))
}

/// The address of a path in this site. Returns its host too.
fn chosen(site: &str, path: &str) -> Result<(String, Url), Problem> {
    let invalid = || problem!("error-invalid-address");
    let (host, site) = checked(site)?;
    let base = format!("{}/", site.as_str().trim_end_matches('/'));
    let url = Url::parse(&format!("{base}{path}")).map_err(|_| invalid())?;
    // The path must not leave the site.
    if !url.as_str().starts_with(&base) {
        return Err(invalid());
    }
    Ok((host, url))
}

/// Escapes what has a meaning in an address.
pub fn encoded(value: &str) -> String {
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
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use serde_json::json;

    use super::Network;
    use crate::{File, Github, Plugin, Prometheus, Telegram};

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
    fn the_human_chooses_a_site() {
        let address = |site: &str, url: &str| {
            let settings = [("url".to_owned(), site.to_owned())].into();
            super::address(&Prometheus.manifest(), &settings, url)
                .map(|(host, url)| (host, String::from(url)))
        };
        for (site, full) in [
            ("http://10.8.0.1:9090", "http://10.8.0.1:9090/api?a=%7B"),
            ("http://10.8.0.1:9090/", "http://10.8.0.1:9090/api?a=%7B"),
            ("http://prometheus:9090", "http://prometheus:9090/api?a=%7B"),
            ("https://a.fr/metrics", "https://a.fr/metrics/api?a=%7B"),
            ("http://[fd00::1]:9090", "http://[fd00::1]:9090/api?a=%7B"),
        ] {
            assert_eq!(address(site, "{url}/api?a=%7B").unwrap().1, full);
            let alone = address(site, "{url}").unwrap().1;
            assert_eq!(alone.trim_end_matches('/'), site.trim_end_matches('/'));
        }
        for wrong in [
            "",
            "10.8.0.1:9090",
            "prometheus:9090",
            "file:///etc/passwd",
            "http://a:b@10.8.0.1",
            "http://10.8.0.1/?a=b",
            "http://10.8.0.1/#a",
        ] {
            assert!(address(wrong, "{url}/api").is_err(), "{wrong}");
            assert!(address(wrong, "{url}").is_err(), "{wrong}");
        }
        let site = "http://10.8.0.1/metrics";
        for wrong in [
            "{url}/../admin",
            "{url}.evil.com/",
            "{url}@evil.com/",
            "http://10.8.0.1/",
        ] {
            assert!(address(site, wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn forms_hold_fields_then_a_file() {
        let file = File {
            field: "photo",
            name: "a.png",
            kind: "image/png",
            content: vec![0, 255],
        };
        let form = super::form(&[("chat_id", "7"), ("caption", "é")], &file, "b");
        let expected = b"--b\r\ncontent-disposition: form-data; name=\"chat_id\"\r\n\r\n7\r\n\
            --b\r\ncontent-disposition: form-data; name=\"caption\"\r\n\r\n\xc3\xa9\r\n\
            --b\r\ncontent-disposition: form-data; name=\"photo\"; filename=\"a.png\"\r\n\
            content-type: image/png\r\n\r\n\x00\xff\r\n--b--\r\n";
        assert_eq!(form, expected);
    }

    #[test]
    fn secrets_are_written_in_headers() {
        let manifest = crate::Manifest {
            headers: vec![("authorization".into(), "Bearer {url}".into())],
            ..Prometheus.manifest()
        };
        let settings = [("url".to_owned(), "a/b c".to_owned())].into();
        let headers: Vec<_> = super::headers(&manifest, &settings).collect();
        assert_eq!(
            headers,
            [("authorization".to_owned(), "Bearer a/b c".to_owned())]
        );
        assert_eq!(super::headers(&manifest, &[].into()).count(), 0);
    }

    #[test]
    fn a_chosen_site_is_reached_without_encryption() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", server.local_addr().unwrap());
        let answering = std::thread::spawn(move || {
            let (mut client, _) = server.accept().unwrap();
            let mut request = [0; 1024];
            let size = client.read(&mut request).unwrap();
            let answer = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n42";
            client.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&request[..size]).into_owned()
        });
        let settings = [("url".to_owned(), site)].into();
        let answer = Network::default()
            .ask(&Prometheus.manifest(), &settings, "{url}/api", None)
            .unwrap();
        assert_eq!((answer.status, answer.body), (200, json!(42)));
        assert!(answering.join().unwrap().starts_with("GET /api HTTP/1.1"));
    }

    #[test]
    fn answers_are_found_among_events() {
        let events = |text: &str| super::event(text.as_bytes(), &json!(1));
        let stream = "event: message\ndata: {\"method\":\"ping\",\"id\":1}\n\n: comment\n\n\
             data: {\"id\":2,\"result\":0}\n\ndata: {\"id\":1,\r\ndata:\"result\":7}\r\n\r\nrest";
        assert_eq!(events(stream), Some(json!({ "id": 1, "result": 7 })));
        assert_eq!(events("data: {\"id\":2}\n\n"), None);
    }

    #[test]
    fn downloads_come_from_announced_sites() {
        let is_allowed = |url| super::download(&Github.manifest(), url).is_some();
        assert!(is_allowed("https://logs1.blob.core.windows.net/a?sig=b"));
        for wrong in [
            "http://logs1.blob.core.windows.net/a",
            "https://logs1.blob.core.windows.net:8443/a",
            "https://a:b@logs1.blob.core.windows.net/a",
            "https://blob.core.windows.net.evil.com/a",
            "https://evil.com/.blob.core.windows.net",
            "https://127.0.0.1/a",
            "/a",
        ] {
            assert!(!is_allowed(wrong), "{wrong}");
        }
        let telegram = Telegram.manifest();
        assert!(super::download(&telegram, "https://logs1.blob.core.windows.net/a").is_none());
    }

    #[test]
    fn only_the_end_of_long_texts_is_kept() {
        let text: Vec<_> = (0..9_000_000_u32).map(|i| (i % 251) as u8).collect();
        let end = |size| super::ending(&*text, size).unwrap();
        assert_eq!(end(1000), text[text.len() - 1000..]);
        assert_eq!(end(text.len() + 1), text);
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
