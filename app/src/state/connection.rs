use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use client::{Api, Error, Http};
use gpui::{App, Task};

/// Names the entry of the system's keychain. Development has its own, so that it
/// never replaces the one of the installed app.
const KEYCHAIN_ENTRY: &str = if cfg!(debug_assertions) {
    "le-collegue-dev"
} else {
    "le-collegue"
};

/// The port of an API on this machine, unless told otherwise.
const LOCAL_PORT: u16 = 3000;

/// How to reach an API.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    /// See [`Http::new`].
    pub address: String,
    /// It opens everything: it must never be shown nor logged.
    pub token: String,
}

impl Credentials {
    /// From what the human typed.
    pub fn typed(address: &str, token: &str) -> Self {
        Self {
            address: complete(address),
            token: token.trim().into(),
        }
    }
}

/// Connects to an API and checks that it accepts the token. This blocks.
pub type Connect = Arc<dyn Fn(&Credentials) -> Result<Arc<dyn Api>, Error> + Send + Sync>;

/// Connects to a real API.
pub fn connect(credentials: &Credentials) -> Result<Arc<dyn Api>, Error> {
    // It could not even be sent.
    if !credentials
        .token
        .bytes()
        .all(|byte| byte.is_ascii_graphic())
    {
        return Err(Error::Unauthorized);
    }
    let http = Http::new(&credentials.address, &credentials.token)?;
    http.check()?;
    Ok(Arc::new(http))
}

/// What was saved in the keychain, if anything.
pub fn load(cx: &App) -> Task<Result<Option<Credentials>, ()>> {
    let saved = cx.read_credentials(KEYCHAIN_ENTRY);
    cx.background_executor().spawn(async move {
        let Some((address, token)) = saved.await.map_err(drop)? else {
            return Ok(None);
        };
        let token = String::from_utf8(token).map_err(drop)?;
        Ok(Some(Credentials { address, token }))
    })
}

/// Replaces what is saved in the keychain.
pub fn save(credentials: &Credentials, cx: &App) -> Task<Result<(), ()>> {
    let Credentials { address, token } = credentials.clone();
    cx.spawn(async move |cx| {
        // Elsewhere, entries for two addresses would live side by side.
        if !cfg!(target_os = "macos") {
            // Fails if there was nothing.
            let _ = cx.update(|cx| forget(cx)).await;
        }
        cx.update(|cx| cx.write_credentials(KEYCHAIN_ENTRY, &address, token.as_bytes()))
            .await
            .map_err(drop)
    })
}

/// Removes what is saved in the keychain.
pub fn forget(cx: &App) -> Task<Result<(), ()>> {
    let forgotten = cx.delete_credentials(KEYCHAIN_ENTRY);
    cx.background_executor()
        .spawn(async move { forgotten.await.map_err(drop) })
}

/// Adds what is usually left out of an address: `https://`, except on this machine.
fn complete(address: &str) -> String {
    let address = address.trim();
    if address.is_empty() || address.starts_with("https://") {
        return address.into();
    }
    let bare = address.strip_prefix("http://").unwrap_or(address);
    let bare = bare.strip_suffix('/').unwrap_or(bare);
    let local = match bare.strip_prefix("localhost") {
        Some(port) if port.is_empty() || port.starts_with(':') => format!("127.0.0.1{port}"),
        _ => bare.into(),
    };
    let socket = local.parse::<SocketAddr>().ok().or_else(|| {
        let ip: IpAddr = local.parse().ok()?;
        Some(SocketAddr::new(ip, LOCAL_PORT))
    });
    match socket {
        Some(socket) if socket.ip().is_loopback() => socket.to_string(),
        // Refused later, rather than changed without a word.
        _ if address.starts_with("http://") => address.into(),
        _ => format!("https://{address}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_completed() {
        for (typed, expected) in [
            (" collegue.example.com ", "https://collegue.example.com"),
            ("https://a.example.com/", "https://a.example.com/"),
            ("203.0.113.7", "https://203.0.113.7"),
            ("203.0.113.7:8443", "https://203.0.113.7:8443"),
            ("localhost", "127.0.0.1:3000"),
            ("http://localhost:4000/", "127.0.0.1:4000"),
            ("127.0.0.1", "127.0.0.1:3000"),
            ("localhost.example.com", "https://localhost.example.com"),
            ("http://203.0.113.7", "http://203.0.113.7"),
            (" http://10.8.0.1:4000 ", "http://10.8.0.1:4000"),
            // Encryption is given up only when asked.
            ("10.8.0.1:4000", "https://10.8.0.1:4000"),
            ("", ""),
        ] {
            assert_eq!(complete(typed), expected, "{typed}");
        }
    }

    #[test]
    fn unusable_credentials_are_refused() {
        let error = |address, token| connect(&Credentials::typed(address, token)).err();
        let refused = error("http://203.0.113.7", "token");
        assert!(matches!(refused, Some(Error::InvalidAddress(_))));
        assert_eq!(error("localhost:1", "clé"), Some(Error::Unauthorized));
        let refused = error("localhost:1", "token");
        assert!(matches!(refused, Some(Error::Unreachable(_))));
    }
}
