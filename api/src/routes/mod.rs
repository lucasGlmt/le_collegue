//! The HTTP layer: translates requests to calls to the [`Supervisor`].
//!
//! To add a route, write its handler with `#[utoipa::path]` and register it in
//! its module's `router()` with `routes!`: it is then served and documented.

mod colleagues;
mod error;
mod extract;
mod health;
mod missions;

use std::sync::Arc;

use axum::Router;
use axum::extract::Request;
use axum::http::{HeaderMap, Uri, header, uri::Authority};
use axum::middleware::{self, Next};
use axum::response::Response;
use tower_http::trace::TraceLayer;
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use utoipa_swagger_ui::SwaggerUi;

use crate::Supervisor;
use error::ApiError;

/// State shared by all handlers.
type Shared = Arc<Supervisor>;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Le collègue",
        description = "Runs proactive agents and administers them."
    ),
    tags(
        (name = "colleagues", description = "The agents themselves"),
        (name = "missions", description = "What agents are working on"),
        (name = "health", description = "State of the server"),
    )
)]
struct ApiDoc;

/// The whole API. Its documentation is served at `/docs`, and its OpenAPI
/// description at `/openapi.json`.
pub fn router(supervisor: Arc<Supervisor>) -> Router {
    let (router, openapi) = OpenApiRouter::with_openapi(ApiDoc::openapi())
        .routes(routes!(health::health))
        .nest("/v1/colleagues", colleagues::router())
        .nest("/v1/missions", missions::router())
        .split_for_parts();

    router
        .with_state(supervisor)
        .merge(SwaggerUi::new("/docs").url("/openapi.json", openapi))
        .fallback(async || ApiError::not_found("this route does not exist"))
        .method_not_allowed_fallback(async || ApiError::method_not_allowed())
        .layer(middleware::from_fn(only_local_hosts))
        .layer(TraceLayer::new_for_http())
}

/// Rejects requests made through a domain name that is not local.
///
/// Otherwise, a website could point its own domain to this machine and use the
/// API from the browser of whoever visits it (DNS rebinding).
async fn only_local_hosts(
    uri: Uri,
    headers: HeaderMap,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok()?.parse::<Authority>().ok())
        .or_else(|| uri.authority().cloned());

    match host.as_ref().map(Authority::host) {
        Some("localhost" | "127.0.0.1" | "[::1]") => Ok(next.run(request).await),
        _ => Err(ApiError::forbidden_host()),
    }
}

/// Runs a blocking call to the supervisor without blocking the server.
async fn blocking<T: Send + 'static>(
    supervisor: Shared,
    call: impl FnOnce(&Supervisor) -> Result<T, crate::SupervisorError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(move || call(&supervisor))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::from)
}
