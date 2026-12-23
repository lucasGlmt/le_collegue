//! Uses the app as a browser would, in front of a fake API.

use std::net::SocketAddr;
use std::path::PathBuf;

use admin::Config;
use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, Method, Response, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use server::Secret;
use tower::ServiceExt;

const PASSWORD: &str = "the password";
const TOKEN: &str = "the token";

/// An API answering what it received, or 401 without the token.
async fn start_api() -> SocketAddr {
    let echo = async |request: Request| {
        let (parts, body) = request.into_parts();
        let authorization = &parts.headers[header::AUTHORIZATION];
        if authorization != format!("Bearer {TOKEN}").as_str() {
            return (StatusCode::UNAUTHORIZED, axum::Json(json!({})));
        }
        let body = body.collect().await.unwrap().to_bytes();
        let received = json!({
            "method": parts.method.as_str(),
            "uri": parts.uri.to_string(),
            "body": String::from_utf8_lossy(&body),
            "cookie": parts.headers.contains_key(header::COOKIE),
        });
        (StatusCode::ACCEPTED, axum::Json(received))
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, Router::new().fallback(echo))
            .await
            .unwrap();
    });
    address
}

struct Client {
    router: Router,
    web: PathBuf,
}

impl Client {
    async fn new() -> Self {
        Self::with_api(start_api().await, TOKEN)
    }

    fn with_api(api_address: SocketAddr, token: &str) -> Self {
        let web = std::env::temp_dir().join(format!("admin-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&web).unwrap();
        std::fs::write(web.join("index.html"), "the app").unwrap();
        std::fs::write(web.join("app.js"), "code").unwrap();

        let router = admin::router(&Config {
            address: ([127, 0, 0, 1], 0).into(),
            host: Some("admin.example.com".into()),
            password: Secret::new(PASSWORD, 1).unwrap(),
            web: web.clone(),
            api_address,
            api_token: Secret::new(token, 1).unwrap(),
        });
        Self {
            router: router.unwrap(),
            web,
        }
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        headers: &[(header::HeaderName, &str)],
        body: Value,
    ) -> Response<Body> {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "localhost:4000")
            .header(header::CONTENT_TYPE, "application/json");
        for (name, value) in headers {
            request
                .headers_mut()
                .unwrap()
                .insert(name, value.parse().unwrap());
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        self.router.clone().oneshot(request).await.unwrap()
    }

    async fn log_in(&self, password: &str) -> Response<Body> {
        let body = json!({ "password": password });
        self.send(Method::POST, "/session", &[], body).await
    }

    /// Opens a session, and returns its cookie.
    async fn cookie(&self) -> String {
        let response = self.log_in(PASSWORD).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        cookie(response.headers())
    }

    async fn get(&self, path: &str, cookie: &str) -> Response<Body> {
        let headers = [(header::COOKIE, cookie)];
        self.send(Method::GET, path, &headers, Value::Null).await
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.web);
    }
}

fn cookie(headers: &HeaderMap) -> String {
    let cookie = headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    cookie.split(';').next().unwrap().into()
}

async fn text(response: Response<Body>) -> String {
    let body = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(body.to_vec()).unwrap()
}

async fn json(response: Response<Body>) -> Value {
    serde_json::from_str(&text(response).await).unwrap()
}

#[tokio::test]
async fn requests_are_forwarded_with_the_token() {
    let client = Client::new().await;
    let cookie = format!("other=1; {}", client.cookie().await);

    let response = client
        .send(
            Method::POST,
            "/api/v1/missions/1/actions?a=b%20c",
            &[
                (header::COOKIE, &cookie),
                (header::AUTHORIZATION, "Bearer mine"),
            ],
            json!({ "type": "pause" }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let received = json(response).await;
    assert_eq!(received["method"], "POST");
    assert_eq!(received["uri"], "/v1/missions/1/actions?a=b%20c");
    assert_eq!(received["body"], r#"{"type":"pause"}"#);
    // The session is none of the API's business.
    assert_eq!(received["cookie"], false);
}

#[tokio::test]
async fn only_the_versioned_routes_are_reachable() {
    let client = Client::new().await;
    let cookie = client.cookie().await;
    for path in [
        "/api/docs",
        "/api/v1/updates",
        "/api/v1/../docs",
        "/api/v1/%2e%2e/docs",
        "/api/@evil.com/v1/",
    ] {
        let response = client.get(path, &cookie).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn api_needs_an_open_session() {
    let client = Client::new().await;
    for cookie in ["", "le_collegue_session=", "le_collegue_session=abc"] {
        for path in ["/api/v1/missions", "/session"] {
            let response = client.get(path, cookie).await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
            assert_eq!(json(response).await["code"], "unauthorized");
        }
    }

    let cookie = client.cookie().await;
    let status = client.get("/session", &cookie).await.status();
    assert_eq!(status, StatusCode::NO_CONTENT);

    let headers = [(header::COOKIE, cookie.as_str())];
    client
        .send(Method::DELETE, "/session", &headers, Value::Null)
        .await;
    // Even if the browser kept its cookie.
    let status = client.get("/api/v1/missions", &cookie).await.status();
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn wrong_passwords_are_refused_then_blocked() {
    let client = Client::new().await;
    let response = client.send(Method::POST, "/session", &[], json!({})).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    for _ in 0..5 {
        let response = client.log_in("wrong").await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(!response.headers().contains_key(header::SET_COOKIE));
    }
    let response = client.log_in(PASSWORD).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn other_sites_cannot_use_the_session() {
    let client = Client::new().await;
    let cookie = client.cookie().await;
    for (origin, accepted) in [
        ("http://localhost:4000", true),
        ("http://localhost:5000", false),
        ("https://evil.com", false),
        ("null", false),
    ] {
        let headers = [(header::COOKIE, cookie.as_str()), (header::ORIGIN, origin)];
        let response = client
            .send(Method::POST, "/api/v1/missions", &headers, json!({}))
            .await;
        assert_eq!(
            response.status() == StatusCode::ACCEPTED,
            accepted,
            "{origin}"
        );
    }

    let headers = [(header::HOST, "evil.com")];
    let response = client.send(Method::GET, "/", &headers, Value::Null).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn web_app_is_served_without_a_session() {
    let client = Client::new().await;
    for (path, expected) in [
        ("/", "the app"),
        ("/missions/1", "the app"),
        ("/app.js", "code"),
        ("/../Cargo.toml", "the app"),
    ] {
        let response = client.get(path, "").await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert!(
            response
                .headers()
                .contains_key(header::CONTENT_SECURITY_POLICY)
        );
        assert_eq!(text(response).await, expected, "{path}");
    }
}

#[tokio::test]
async fn failures_of_the_api_do_not_look_like_the_end_of_the_session() {
    // Nothing listens there anymore.
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    for (client, code) in [
        (Client::with_api(closed, TOKEN), "api_unreachable"),
        (
            Client::with_api(start_api().await, "another token"),
            "api_refused",
        ),
    ] {
        let response = client.get("/api/v1/missions", &client.cookie().await).await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(json(response).await["code"], code);
    }
}

#[test]
fn web_app_must_be_built() {
    let error = admin::router(&Config {
        address: ([127, 0, 0, 1], 0).into(),
        host: Some("admin.example.com".into()),
        password: Secret::new(PASSWORD, 1).unwrap(),
        web: "/nowhere".into(),
        api_address: ([127, 0, 0, 1], 0).into(),
        api_token: Secret::new(TOKEN, 1).unwrap(),
    })
    .unwrap_err();
    assert!(error.to_string().contains("npm"), "{error}");
}

#[tokio::test]
async fn domain_of_the_app_must_be_encrypted() {
    let client = Client::new().await;
    let log_in = async |origin| {
        let headers = [
            (header::HOST, "admin.example.com"),
            (header::ORIGIN, origin),
        ];
        let body = json!({ "password": PASSWORD });
        client.send(Method::POST, "/session", &headers, body).await
    };

    let response = log_in("https://admin.example.com").await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("; Secure"), "{cookie}");
    for origin in ["http://admin.example.com", "https://localhost:4000"] {
        assert_eq!(log_in(origin).await.status(), StatusCode::FORBIDDEN);
    }

    // Locally, it is not.
    let response = client.log_in(PASSWORD).await;
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(!cookie.contains("Secure"), "{cookie}");
}
