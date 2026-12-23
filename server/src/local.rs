use std::net::{AddrParseError, IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header, uri::Authority};
use axum::middleware::Next;
use axum::response::Response;
use thiserror::Error;

/// Errors about the address of a server.
#[derive(Debug, Error)]
pub enum AddressError {
    /// It is not an address and a port.
    #[error("expected an address such as 127.0.0.1:3000: {0}")]
    Invalid(#[from] AddrParseError),
    /// Other machines could reach it.
    #[error("{0} is not local, but the server is not encrypted")]
    Public(SocketAddr),
}

/// Reads the address of a server, which must only be reachable from this
/// machine.
///
/// # Errors
///
/// Any [`AddressError`].
pub fn local_address(address: &str) -> Result<SocketAddr, AddressError> {
    let address: SocketAddr = address.parse()?;
    if !address.ip().is_loopback() {
        return Err(AddressError::Public(address));
    }
    Ok(address)
}

/// Reads the address where a server listens. Unless `allow_public`, it must be
/// [local](local_address).
///
/// Allowing others only makes sense if something else protects the server, such
/// as a container whose ports are published on this machine only, or behind a
/// proxy that encrypts.
///
/// # Errors
///
/// Any [`AddressError`].
pub fn listen_address(address: &str, allow_public: bool) -> Result<SocketAddr, AddressError> {
    if allow_public {
        Ok(address.parse()?)
    } else {
        local_address(address)
    }
}

/// Reads the address where a server of this machine listens, to connect to it.
/// If it listens everywhere, this is its local address.
///
/// # Errors
///
/// Any [`AddressError`].
pub fn connect_address(address: &str) -> Result<SocketAddr, AddressError> {
    let mut parsed: SocketAddr = address.parse()?;
    match parsed.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => parsed.set_ip(Ipv4Addr::LOCALHOST.into()),
        IpAddr::V6(ip) if ip.is_unspecified() => parsed.set_ip(Ipv6Addr::LOCALHOST.into()),
        _ => return local_address(address),
    }
    Ok(parsed)
}

/// The name through which a request was made, without the port.
fn requested_host(request: &Request) -> Option<String> {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|host| host.to_str().ok()?.parse::<Authority>().ok())
        .or_else(|| request.uri().authority().cloned())?;
    Some(host.host().to_ascii_lowercase())
}

/// Whether this name always means this machine.
fn is_local_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

/// Middleware rejecting requests made through a name that is neither local nor
/// `domain`, in lowercase.
///
/// Otherwise, a website could point its own domain to this machine and use the
/// server from the browser of whoever visits it (DNS rebinding).
pub async fn only_known_hosts(
    State(domain): State<Option<Arc<str>>>,
    request: Request,
    next: Next,
) -> Response {
    match requested_host(&request) {
        Some(host) if is_local_host(&host) || Some(&*host) == domain.as_deref() => {
            next.run(request).await
        }
        _ => forbidden_host(),
    }
}

/// The answer to requests made through a name that is not expected.
fn forbidden_host() -> Response {
    crate::error(
        StatusCode::FORBIDDEN,
        "forbidden_host",
        "this server can't be reached through this address",
    )
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::routing::get;
    use axum::{Router, middleware};
    use tower::ServiceExt;

    use super::*;

    #[test]
    fn only_local_addresses_are_accepted() {
        assert!(local_address("127.0.0.1:80").is_ok());
        assert!(local_address("[::1]:80").is_ok());
        for address in ["0.0.0.0:80", "192.168.1.2:80", "[::]:80"] {
            assert!(
                matches!(local_address(address), Err(AddressError::Public(_))),
                "{address}"
            );
        }
        assert!(matches!(
            local_address("localhost"),
            Err(AddressError::Invalid(_))
        ));
    }

    #[test]
    fn listening_elsewhere_must_be_allowed() {
        assert!(listen_address("0.0.0.0:80", false).is_err());
        assert!(listen_address("0.0.0.0:80", true).is_ok());
        assert!(listen_address("nowhere", true).is_err());
    }

    #[test]
    fn server_that_listens_everywhere_is_reached_locally() {
        for (address, expected) in [
            ("0.0.0.0:80", "127.0.0.1:80"),
            ("[::]:80", "[::1]:80"),
            ("127.0.0.1:80", "127.0.0.1:80"),
        ] {
            assert_eq!(connect_address(address).unwrap().to_string(), expected);
        }
        assert!(connect_address("192.168.1.2:80").is_err());
    }

    #[tokio::test]
    async fn only_known_hosts_are_accepted() {
        let router =
            Router::new()
                .route("/", get(|| async {}))
                .layer(middleware::from_fn_with_state(
                    Some(Arc::from("ada.example.com")),
                    only_known_hosts,
                ));

        for (host, accepted) in [
            ("localhost", true),
            ("localhost:3000", true),
            ("127.0.0.1:3000", true),
            ("[::1]:3000", true),
            ("ada.example.com", true),
            ("Ada.example.com:443", true),
            ("bob.ada.example.com", false),
            ("evil.com", false),
            ("evil.com:3000", false),
            ("localhost.evil.com", false),
        ] {
            let request = Request::builder()
                .header(header::HOST, host)
                .body(Body::empty())
                .unwrap();
            let status = router.clone().oneshot(request).await.unwrap().status();
            assert_eq!(status == StatusCode::OK, accepted, "{host}: {status}");
        }
    }
}
