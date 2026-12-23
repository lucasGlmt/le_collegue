//! Skills to read web pages.
//!
//! | Skill | Approval |
//! |---|---|
//! | `read_trusted_page`, only on the sites chosen by the human | no |
//! | `read_web_page`, on any site | yes |
//!
//! An address can carry information out: a malicious page could convince an
//! agent to open `https://evil.com/?q=<content of a file>`. This is why reading
//! needs an approval, except on trusted sites.
//!
//! Only public addresses are reachable: neither this machine nor its local
//! network are.

use std::io::{self, ErrorKind, Read};
use std::net::IpAddr;
use std::time::Duration;

use engine::{BoxError, Skill};
use ureq::http::{Uri, header};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use url::{Host, Url};

use crate::html;
use crate::text::{part, split_start};

/// Size of the biggest page that can be read, in bytes.
const MAX_SIZE: u64 = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const TIMEOUT: Duration = Duration::from_secs(30);
/// Some sites reject requests that don't look like the ones of a browser.
const USER_AGENT: &str = "Mozilla/5.0 (compatible; agent)";

/// Access to the web.
#[derive(Debug, Clone)]
pub struct Web {
    agent: ureq::Agent,
    trusted: Vec<String>,
}

impl Web {
    /// Trusts some sites, given by their domain such as `example.com`, which
    /// includes its subdomains.
    ///
    /// # Errors
    ///
    /// If a site is not a domain name.
    pub fn new<S: AsRef<str>>(trusted: impl IntoIterator<Item = S>) -> Result<Self, BoxError> {
        Self::reaching(trusted, is_public)
    }

    /// Same as [`new`](Self::new), choosing which addresses can be reached.
    fn reaching<S: AsRef<str>>(
        trusted: impl IntoIterator<Item = S>,
        accepts: fn(IpAddr) -> bool,
    ) -> Result<Self, BoxError> {
        let trusted = trusted
            .into_iter()
            .map(|site| domain(site.as_ref()))
            .collect::<Result<_, _>>()?;

        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .user_agent(USER_AGENT)
            .http_status_as_error(false)
            // Followed by hand, to check where they lead.
            .max_redirects(0)
            .max_redirects_will_error(false)
            // A proxy would resolve names by itself, without any check.
            .proxy(None)
            .build();
        let resolver = FilteredResolver {
            resolver: DefaultResolver::default(),
            accepts,
        };
        Ok(Self {
            agent: ureq::Agent::with_parts(config, DefaultConnector::default(), resolver),
            trusted,
        })
    }

    /// The skills using this access. Without any trusted site, there is only
    /// `read_web_page`.
    pub fn skills(&self) -> Vec<Box<dyn Skill>> {
        let mut skills: Vec<Box<dyn Skill>> = vec![Box::new(ReadWebPage(self.clone()))];
        if !self.trusted.is_empty() {
            skills.push(Box::new(ReadTrustedPage::new(self.clone())));
        }
        skills
    }

    fn trusts(&self, url: &Url) -> bool {
        let Some(Host::Domain(host)) = url.host() else {
            return false;
        };
        self.trusted.iter().any(|site| {
            host.strip_suffix(site.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        })
    }

    /// Reads a page as text, checking each address with `check`.
    fn read(
        &self,
        input: &str,
        check: impl Fn(&Url) -> Result<(), BoxError>,
    ) -> Result<String, BoxError> {
        let (address, start) = split_start(input)?;
        let mut url = Url::parse(address).map_err(|error| format!("invalid address: {error}"))?;

        for _ in 0..=MAX_REDIRECTS {
            if !matches!(url.scheme(), "http" | "https") {
                return Err("only http and https addresses can be read".into());
            }
            if !url.username().is_empty() || url.password().is_some() {
                return Err("the address must not contain credentials".into());
            }
            check(&url)?;

            let mut response = self.agent.get(url.as_str()).call()?;
            let status = response.status();
            let location = response.headers().get(header::LOCATION);
            if let (true, Some(location)) = (status.is_redirection(), location) {
                url = url.join(location.to_str()?)?;
                continue;
            }
            if !status.is_success() {
                return Err(format!("the site answered {status}").into());
            }
            return Ok(part(&text(response.body_mut(), &url)?, start));
        }
        Err("too many redirections".into())
    }
}

/// Checks and normalizes a domain name.
fn domain(site: &str) -> Result<String, BoxError> {
    match Host::parse(site.trim()) {
        // A top-level domain would trust far too many sites.
        Ok(Host::Domain(domain)) if domain.trim_matches('.').contains('.') => Ok(domain),
        _ => Err(format!("{site:?} is not a domain such as example.com").into()),
    }
}

/// Reads the body found at `url` as text, if it is one.
fn text(body: &mut ureq::Body, url: &Url) -> Result<String, BoxError> {
    let mime = body.mime_type().unwrap_or("text/html").to_lowercase();
    let is_html = matches!(mime.as_str(), "text/html" | "application/xhtml+xml");
    let is_text =
        mime.starts_with("text/") || ["json", "xml"].iter().any(|format| mime.ends_with(format));
    if !is_html && !is_text {
        return Err(format!("this is not a text but {mime}").into());
    }

    let mut bytes = Vec::new();
    body.with_config()
        .limit(MAX_SIZE + 1)
        .lossy_utf8(true)
        .reader()
        // The limit above is before decompression.
        .take(MAX_SIZE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SIZE {
        return Err("the page is too big (more than 2 MiB)".into());
    }

    let text = String::from_utf8_lossy(&bytes);
    Ok(if is_html {
        html::to_text(&text, url)
    } else {
        text.into_owned()
    })
}

/// Resolves names, but only to accepted addresses.
///
/// Checking the address actually connected to, rather than the name, can't be
/// tricked by a name that leads to a private address.
#[derive(Debug)]
struct FilteredResolver {
    resolver: DefaultResolver,
    accepts: fn(IpAddr) -> bool,
}

impl Resolver for FilteredResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut accepted = self.empty();
        for address in self.resolver.resolve(uri, config, timeout)?.iter() {
            if (self.accepts)(address.ip()) {
                accepted.push(*address);
            }
        }
        if accepted.is_empty() {
            return Err(ureq::Error::Io(io::Error::new(
                ErrorKind::PermissionDenied,
                "this address is not public",
            )));
        }
        Ok(accepted)
    }
}

/// Whether an address is on the internet, and not on a local network.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_documentation()
                // This network, multicast and reserved addresses.
                || a == 0
                || a >= 224
                // Networks of internet providers, special uses, benchmarks.
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (18..20).contains(&b)))
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            // Public addresses are all in 2000::/3, which also holds special
            // uses, documentation, and tunnels to any IPv4 address (6to4).
            (a & 0xE000) == 0x2000
                && !(a == 0x2001 && b < 0x0200)
                && !(a == 0x2001 && b == 0x0DB8)
                && a != 0x2002
        }
    }
}

struct ReadWebPage(Web);

impl Skill for ReadWebPage {
    fn name(&self) -> &str {
        "read_web_page"
    }

    fn description(&self) -> &str {
        "Reads any public web page as text. The input is its full address. Long pages are read in \
         parts: the output then ends with the character to continue from, to be given alone on a \
         second line of the input."
    }

    fn requires_approval(&self) -> bool {
        true
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        self.0.read(input, |_| Ok(()))
    }
}

struct ReadTrustedPage {
    web: Web,
    description: String,
}

impl ReadTrustedPage {
    fn new(web: Web) -> Self {
        let description = format!(
            "Same as read_web_page without any approval, but only for these sites and their \
             subdomains: {}.",
            web.trusted.join(", ")
        );
        Self { web, description }
    }
}

impl Skill for ReadTrustedPage {
    fn name(&self) -> &str {
        "read_trusted_page"
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        self.web.read(input, |url| {
            if self.web.trusts(url) {
                return Ok(());
            }
            Err(format!("{url} is not on a trusted site: use read_web_page").into())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::*;
    use crate::text::MAX_CHARS;

    /// Starts a site answering `respond(path)` as a raw HTTP response, and
    /// returns its port.
    fn serve(respond: impl Fn(&str) -> Vec<u8> + Send + 'static) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let first = lines.next().unwrap().unwrap();
                while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
                let path = first.split(' ').nth(1).unwrap();
                // The client may stop reading before the end.
                let _ = stream.write_all(&respond(path));
            }
        });
        port
    }

    fn page(content_type: &str, body: impl AsRef<[u8]>) -> Vec<u8> {
        let mut response =
            format!("HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\nconnection: close\r\n\r\n")
                .into_bytes();
        response.extend(body.as_ref());
        response
    }

    fn redirect(location: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 302 Found\r\nlocation: {location}\r\ncontent-length: 0\r\n\
             connection: close\r\n\r\n"
        )
        .into_bytes()
    }

    /// Reads a page of a local site, with an access that allows it.
    fn read(port: u16, path: &str) -> Result<String, String> {
        let web = Web::reaching([""; 0], |_| true).unwrap();
        run(
            &web,
            "read_web_page",
            &format!("http://127.0.0.1:{port}{path}"),
        )
    }

    fn run(web: &Web, name: &str, input: &str) -> Result<String, String> {
        let mut skills = web.skills();
        let skill = skills.iter_mut().find(|skill| skill.name() == name);
        skill.unwrap().run(input).map_err(|error| error.to_string())
    }

    #[test]
    fn only_trusted_sites_need_no_approval() {
        let list = |web: Web| -> Vec<_> {
            web.skills()
                .iter()
                .map(|skill| (skill.name().to_owned(), skill.requires_approval()))
                .collect()
        };
        assert_eq!(
            list(Web::new([""; 0]).unwrap()),
            [("read_web_page".into(), true)]
        );
        assert_eq!(
            list(Web::new(["example.com"]).unwrap()),
            [
                ("read_web_page".into(), true),
                ("read_trusted_page".into(), false)
            ]
        );
    }

    #[test]
    fn html_is_read_as_text() {
        let port = serve(|_| {
            page(
                "text/html; charset=utf-8",
                "<html><head><title>T</title><script>evil()</script></head>\
                 <body><h1>Météo</h1><p>Il <b>pleut</b>.</p><a href='/x'>Suite</a></body></html>",
            )
        });
        assert_eq!(
            read(port, "/").unwrap(),
            format!("# T\n\n# Météo\n\nIl pleut.\n\nSuite (http://127.0.0.1:{port}/x)")
        );
    }

    #[test]
    fn other_texts_are_read_as_they_are() {
        let port = serve(|path| match path {
            "/json" => page("application/json", r#"{"a": "<b>"}"#),
            "/feed" => page("application/rss+xml", "<rss/>"),
            "/latin" => page("text/plain; charset=iso-8859-1", b"\xE9t\xE9"),
            _ => page("image/png", b"\x89PNG"),
        });
        assert_eq!(read(port, "/json").unwrap(), r#"{"a": "<b>"}"#);
        assert_eq!(read(port, "/feed").unwrap(), "<rss/>");
        assert_eq!(read(port, "/latin").unwrap(), "été");
        assert!(read(port, "/image").unwrap_err().contains("image/png"));
    }

    #[test]
    fn long_pages_are_read_in_parts() {
        let port = serve(|_| page("text/plain", "a".repeat(MAX_CHARS) + "end"));
        let first = read(port, "/").unwrap();
        assert!(first.ends_with("[continues from character 3500]"));
        assert_eq!(read(port, "/\n3500").unwrap(), "end");
    }

    #[test]
    fn failures_are_errors() {
        let port = serve(|path| match path {
            "/big" => page("text/plain", vec![b'a'; MAX_SIZE as usize + 1]),
            "/loop" => redirect("/loop"),
            _ => {
                b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_vec()
            }
        });
        assert!(read(port, "/missing").unwrap_err().contains("404"));
        assert!(read(port, "/big").unwrap_err().contains("too big"));
        assert!(read(port, "/loop").unwrap_err().contains("redirections"));
    }

    #[test]
    fn redirections_are_followed_and_checked() {
        let port = serve(|path| match path {
            "/start" => redirect("/end"),
            "/file" => redirect("file:///etc/passwd"),
            _ => page("text/plain", "arrived"),
        });
        assert_eq!(read(port, "/start").unwrap(), "arrived");
        assert!(read(port, "/file").unwrap_err().contains("only http"));
    }

    #[test]
    fn trusted_page_cannot_redirect_to_another_site() {
        // Names ending with "localhost" lead to this machine.
        let port = serve(|path| match path {
            "/out" => redirect("http://evil.localhost/?stolen"),
            _ => page("text/plain", "trusted"),
        });
        let mut web = Web::reaching(["good.localhost"], |_| true).unwrap();
        let input = |path| format!("http://good.localhost:{port}{path}");
        // Does not depend on how the system resolves such names.
        web.agent = ureq::Agent::with_parts(
            web.agent.config().clone(),
            DefaultConnector::default(),
            Local,
        );

        assert_eq!(
            run(&web, "read_trusted_page", &input("/")).unwrap(),
            "trusted"
        );
        let error = run(&web, "read_trusted_page", &input("/out")).unwrap_err();
        assert!(error.contains("not on a trusted site"), "{error}");
    }

    /// Resolves all names to this machine.
    #[derive(Debug)]
    struct Local;

    impl Resolver for Local {
        fn resolve(
            &self,
            uri: &Uri,
            _: &ureq::config::Config,
            _: NextTimeout,
        ) -> Result<ResolvedSocketAddrs, ureq::Error> {
            let mut addresses = self.empty();
            addresses.push(([127, 0, 0, 1], uri.port_u16().unwrap_or(80)).into());
            Ok(addresses)
        }
    }

    #[test]
    fn trust_covers_subdomains_only() {
        let web = Web::new(["Example.com"]).unwrap();
        for (url, trusted) in [
            ("https://example.com/a", true),
            ("https://EXAMPLE.com", true),
            ("https://www.example.com", true),
            ("https://badexample.com", false),
            ("https://example.com.evil.com", false),
            ("https://evil.com/example.com", false),
            ("https://evil.com#.example.com", false),
        ] {
            assert_eq!(web.trusts(&Url::parse(url).unwrap()), trusted, "{url}");
        }
        for site in ["", "com", ".com", "com.", "https://example.com", "1.2.3.4"] {
            assert!(Web::new([site]).is_err(), "{site}");
        }
    }

    #[test]
    fn this_machine_is_not_reachable() {
        let port = serve(|_| page("text/plain", "secret"));
        let web = Web::new([""; 0]).unwrap();
        for host in ["127.0.0.1", "localhost", "[::ffff:127.0.0.1]", "2130706433"] {
            let error = run(&web, "read_web_page", &format!("http://{host}:{port}/"));
            assert!(error.unwrap_err().contains("not public"), "{host}");
        }
    }

    #[test]
    fn dangerous_addresses_are_refused() {
        let web = Web::new([""; 0]).unwrap();
        for url in [
            "file:///etc/passwd",
            "ftp://a.com",
            "a.com",
            "",
            "http://u:p@a.com",
        ] {
            assert!(run(&web, "read_web_page", url).is_err(), "{url}");
        }
    }

    #[test]
    fn local_addresses_are_not_public() {
        for ip in [
            "1.1.1.1",
            "93.184.216.34",
            "2606:4700:4700::1111",
            "2a00::1",
        ] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "192.0.0.1",
            "192.168.1.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:10.0.0.1",
            "64:ff9b::a00:1",
            "fc00::1",
            "fe80::1",
            "ff02::1",
            "2001::1",
            "2001:db8::1",
            "2002:a00:1::",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
    }
}
