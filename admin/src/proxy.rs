//! Forwards requests to the API.

use std::net::SocketAddr;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use reqwest::Url;
use reqwest::redirect::Policy;
use server::Secret;

/// Acting on a mission waits for the current step of its agent, which may be a
/// slow answer of its LLM.
const TIMEOUT: Duration = Duration::from_secs(150);

pub(crate) struct Api {
    client: reqwest::Client,
    address: SocketAddr,
    token: Secret,
}

impl Api {
    pub(crate) fn new(address: SocketAddr, token: Secret) -> Result<Self, reqwest::Error> {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            // The token must only be sent to the API.
            .redirect(Policy::none())
            .no_proxy()
            .build()?;
        Ok(Self {
            client,
            address,
            token,
        })
    }

    /// Sends a request to `path`, which includes the query. It must be one of the
    /// versioned routes.
    pub(crate) async fn forward(
        &self,
        method: Method,
        path: &str,
        content_type: Option<HeaderValue>,
        body: Bytes,
    ) -> Response {
        let url = Url::parse(&format!("http://{}{path}", self.address));
        // Checked once parsed, as `..` could lead elsewhere.
        let Some(url) = url.ok().filter(|url| url.path().starts_with("/v1/")) else {
            return server::error(StatusCode::NOT_FOUND, "not_found", "invalid path");
        };
        // Answers are only copied once complete, and this one never is.
        if url.path().trim_end_matches('/') == "/v1/updates" {
            return server::error(StatusCode::NOT_FOUND, "not_found", "ask the API directly");
        }

        let mut request = self
            .client
            .request(method, url)
            .bearer_auth(self.token.expose())
            .body(body);
        if let Some(content_type) = content_type {
            request = request.header(header::CONTENT_TYPE, content_type);
        }

        match request.send().await {
            // Not to be mistaken for the end of the session.
            Ok(response) if response.status() == StatusCode::UNAUTHORIZED => server::error(
                StatusCode::BAD_GATEWAY,
                "api_refused",
                "the API refused the token: API_TOKEN must be the same for both programs",
            ),
            Ok(response) => answer(response).await.unwrap_or_else(unreachable),
            Err(error) => unreachable(error),
        }
    }
}

/// Copies the answer of the API.
async fn answer(response: reqwest::Response) -> Result<Response, reqwest::Error> {
    let status = response.status();
    let content_type = response.headers().get(header::CONTENT_TYPE).cloned();
    let mut answer = (status, Body::from(response.bytes().await?)).into_response();
    if let Some(content_type) = content_type {
        answer
            .headers_mut()
            .insert(header::CONTENT_TYPE, content_type);
    }
    Ok(answer)
}

fn unreachable(error: reqwest::Error) -> Response {
    tracing::warn!(%error, "the API can't be reached");
    server::error(
        StatusCode::BAD_GATEWAY,
        "api_unreachable",
        "the API can't be reached: is it started?",
    )
}
