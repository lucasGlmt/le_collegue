use url::{Host, Url};

/// The site that an agent asks to read, if it is what it asks: the domain to trust
/// so that it no longer does.
pub fn requested(skill: &str, input: &str) -> Option<String> {
    if skill != "read_web_page" {
        return None;
    }
    let url = Url::parse(input.lines().next()?.trim()).ok()?;
    let Some(Host::Domain(host)) = url.host() else {
        return None;
    };
    // Subdomains are trusted with their domain, not the other way around.
    let site = match host.strip_prefix("www.") {
        Some(site) if site.contains('.') => site,
        _ => host,
    };
    site.contains('.').then(|| site.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_are_found_in_addresses() {
        let requested = |input| requested("read_web_page", input);
        let flutter = Some("flutter.dev".to_owned());
        assert_eq!(requested("https://flutter.dev/blog/a\n24500"), flutter);
        assert_eq!(requested(" https://www.Flutter.dev:443 "), flutter);
        assert_eq!(
            requested("https://flutter.dev@evil.com/flutter.dev"),
            Some("evil.com".into())
        );
        assert_eq!(
            requested("https://docs.flutter.dev"),
            Some("docs.flutter.dev".into())
        );
        for other in ["", "flutter.dev", "http://localhost", "http://1.2.3.4/"] {
            assert_eq!(requested(other), None, "{other}");
        }
        assert_eq!(super::requested("send_mail", "https://flutter.dev"), None);
    }
}
