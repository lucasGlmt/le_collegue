use std::time::Duration;

use serde::Deserialize;

use crate::{Error, VERSION, compatibility};

const REPOSITORY: &str = "lucasGlmt/le_collegue";
const TIMEOUT: Duration = Duration::from_secs(15);
/// Notes of a version can be long.
const MAX_ANSWER: u64 = 1024 * 1024;

/// A stable version that anyone can download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Such as `1.4.2`.
    pub version: String,
}

impl Release {
    /// Reads the name of a tag, such as `v1.4.2`. `None` for versions to test, and for anything
    /// else.
    fn of_tag(tag: &str) -> Option<Self> {
        let version = tag.strip_prefix('v')?;
        compatibility::numbers(version)?;
        Some(Self {
            version: version.into(),
        })
    }

    /// Whether it is newer than this client.
    pub fn is_new(&self) -> bool {
        self.is_after(VERSION)
    }

    fn is_after(&self, version: &str) -> bool {
        // A client being tested comes before the version that it becomes.
        let (stable, is_tested) = match version.split_once('-') {
            Some((stable, _)) => (stable, true),
            None => (version, false),
        };
        let (new, current) = (
            compatibility::numbers(&self.version),
            compatibility::numbers(stable),
        );
        new > current || (is_tested && new == current)
    }

    /// Where to read about it and download it.
    pub fn url(&self) -> String {
        // Not the one of the answer, which could lead anywhere.
        format!(
            "https://github.com/{REPOSITORY}/releases/tag/v{}",
            self.version
        )
    }

    /// What has to be done with a server of this version to use the client of this release.
    pub fn needs(&self, server: &str) -> Needs {
        match compatibility::check(&self.version, server) {
            Err(_) => Needs::CompatibleServer,
            Ok(()) if compatibility::is_older(server, &self.version) => Needs::NewerServer,
            Ok(()) => Needs::Nothing,
        }
    }
}

/// See [`Release::needs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    /// It works with this server.
    Nothing,
    /// It works, but some features need a newer server.
    NewerServer,
    /// It can't be used with this server.
    CompatibleServer,
}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
}

/// Asks GitHub for the last stable version. Nothing about the human nor their server is sent.
///
/// # Errors
///
/// [`Error::Unreachable`] or [`Error::InvalidResponse`].
pub fn latest() -> Result<Release, Error> {
    // It leaves out versions to test.
    ask(&format!(
        "https://api.github.com/repos/{REPOSITORY}/releases/latest"
    ))
}

fn ask(url: &str) -> Result<Release, Error> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent("le-collegue")
        .build();
    let mut answer = ureq::Agent::from(config)
        .get(url)
        .header("accept", "application/vnd.github+json")
        .call()
        .map_err(|error| Error::Unreachable(error.to_string()))?;
    let answer: Answer = answer
        .body_mut()
        .with_config()
        .limit(MAX_ANSWER)
        .read_json()
        .map_err(|error| Error::InvalidResponse(error.to_string()))?;
    Release::of_tag(&answer.tag_name).ok_or(Error::InvalidResponse(answer.tag_name))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    fn release(version: &str) -> Release {
        Release::of_tag(&format!("v{version}")).unwrap()
    }

    #[test]
    fn only_later_versions_are_new() {
        let new = release("1.10.0");
        for older in ["1.9.9", "1.10.0-rc.2", "0.12.0"] {
            assert!(new.is_after(older), "{older}");
        }
        for other in ["1.10.0", "1.10.1", "1.11.0-rc.1", "2.0.0"] {
            assert!(!new.is_after(other), "{other}");
        }
        for tag in [
            "app-latest",
            "1.0.0",
            "v1.0",
            "v1.0.0-rc.1",
            "v1.0.0/..",
            "v+1.0.0",
        ] {
            assert_eq!(Release::of_tag(tag), None, "{tag}");
        }
    }

    #[test]
    fn servers_to_update_first_are_known() {
        let new = release("1.4.2");
        assert_eq!(new.needs("1.4.0"), Needs::Nothing);
        assert_eq!(new.needs("1.3.0"), Needs::NewerServer);
        assert_eq!(new.needs("0.9.0"), Needs::CompatibleServer);
    }

    #[test]
    fn github_is_told_nothing() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/latest", listener.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let size = stream.read(&mut request).unwrap();
            let body = r#"{ "tag_name": "v1.4.2", "html_url": "https://example.com" }"#;
            let length = body.len();
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
            stream.write_all((head + body).as_bytes()).unwrap();
            String::from_utf8_lossy(&request[..size]).to_lowercase()
        });
        let found = ask(&url).unwrap();
        assert_eq!(found, release("1.4.2"));
        let expected = "https://github.com/lucasGlmt/le_collegue/releases/tag/v1.4.2";
        assert_eq!(found.url(), expected);
        let asked = asked.join().unwrap();
        let mut names: Vec<_> = (asked.lines().skip(1))
            .filter_map(|line| Some(line.split_once(':')?.0))
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["accept", "accept-encoding", "host", "user-agent"]);
        assert!(asked.contains("user-agent: le-collegue\r\n"), "{asked}");
    }
}
