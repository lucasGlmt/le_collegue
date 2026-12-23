use std::net::{AddrParseError, SocketAddr};

use axum::extract::Request;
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

/// Middleware rejecting requests made through a domain name that is not local.
///
/// Otherwise, a website could point its own domain to this machine and use the
/// server from the browser of whoever visits it (DNS rebinding).
pub async fn only_local_hosts(request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|host| host.to_str().ok()?.parse::<Authority>().ok())
        .or_else(|| request.uri().authority().cloned());

    match host.as_ref().map(Authority::host) {
        Some("localhost" | "127.0.0.1" | "[::1]") => next.run(request).await,
        _ => crate::error(
            StatusCode::FORBIDDEN,
            "forbidden_host",
            "this server can only be reached through a local address",
        ),
    }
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

    #[tokio::test]
    async fn only_local_hosts_are_accepted() {
        let router = Router::new()
            .route("/", get(|| async {}))
            .layer(middleware::from_fn(only_local_hosts));

        for (host, accepted) in [
            ("localhost", true),
            ("localhost:3000", true),
            ("127.0.0.1:3000", true),
            ("[::1]:3000", true),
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
