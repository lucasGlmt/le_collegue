//! The HTTP layer: translates requests to calls to the [`Supervisor`].
//!
//! To add a route, write its handler with `#[utoipa::path]` and register it in
//! its module's `router()` with `routes!`: it is then served and documented.

mod administration;
mod colleagues;
mod computer;
mod error;
mod extract;
mod files;
mod general;
mod health;
mod metrics;
mod missions;
mod models;
mod plugins;
mod projects;
mod sites;
mod updates;
mod version;
mod workspace;

use std::sync::Arc;
use std::time::SystemTime;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use jiff::Timestamp;
use server::{Secret, only_known_hosts};
use tower_http::trace::TraceLayer;
use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};
use utoipa::{Modify, OpenApi};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use utoipa_swagger_ui::SwaggerUi;

use crate::Supervisor;
use crate::metrics::measure_http;
use error::ApiError;

/// State shared by all handlers.
type Shared = Arc<Supervisor>;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Le collègue",
        description = "Runs proactive agents and administers them. Requests without the token \
                       are answered with the status 401."
    ),
    modifiers(&Token),
    security(("token" = [])),
    tags(
        (name = "colleagues", description = "The agents themselves"),
        (name = "general", description = "The channel shared with all colleagues"),
        (name = "missions", description = "What agents are working on"),
        (name = "projects", description = "What agents do together, and who did what"),
        (name = "files", description = "What agents work with and produce"),
        (name = "administration", description = "What agents cost, and how they are set up"),
        (name = "computers", description = "Where the human lets agents run commands"),
        (name = "updates", description = "What changes, as it happens"),
        (name = "health", description = "State of the server"),
    )
)]
struct ApiDoc;

/// Documents the token, required by default.
struct Token;

impl Modify for Token {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let scheme = SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer));
        openapi
            .components
            .get_or_insert_default()
            .add_security_scheme("token", scheme);
    }
}

/// The routes open to anyone. They must reveal nothing.
fn public_routes() -> OpenApiRouter<Shared> {
    OpenApiRouter::with_openapi(ApiDoc::openapi()).routes(routes!(health::health))
}

/// The routes that need the token.
fn private_routes() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .nest("/v1/administration", administration::router())
        .nest("/v1/colleagues", colleagues::router())
        .nest("/v1/computers", computer::router())
        .nest("/v1/files", files::router())
        .nest("/v1/general", general::router())
        .nest("/v1/missions", missions::router())
        .nest("/v1/models", models::router())
        .nest("/v1/plugins", plugins::router())
        .nest("/v1/projects", projects::router())
        .nest("/v1/sites", sites::router())
        .nest("/v1/updates", updates::router())
        .nest("/v1/version", version::router())
        .nest("/v1/workspace", workspace::router())
}

/// The route of Prometheus. It needs the token, but can be reached through any name, such as
/// the one of a container: without the token, a website that tricks a browser learns nothing.
fn metrics_routes() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(routes!(metrics::metrics))
}

/// The OpenAPI description of the API.
pub fn openapi() -> utoipa::openapi::OpenApi {
    let routes = public_routes().merge(private_routes());
    routes.merge(metrics_routes()).into_openapi()
}

/// The whole API, for clients knowing the token, reached through a local name or
/// the domain `host`. Its documentation is served at
/// `/docs`, and its OpenAPI description at `/openapi.json`.
pub fn router(supervisor: Arc<Supervisor>, token: Secret, host: Option<String>) -> Router {
    let authenticated = middleware::from_fn_with_state(Arc::new(token), authenticated);
    let (metrics, _) = metrics_routes()
        .layer(authenticated.clone())
        .split_for_parts();
    let seen = middleware::from_fn_with_state(Arc::clone(&supervisor), seen);
    // The last layer comes first.
    let private = private_routes().layer(seen).layer(authenticated);
    let router = public_routes().merge(private);
    let (router, _) = router.split_for_parts();

    router
        .with_state(Arc::clone(&supervisor))
        .merge(SwaggerUi::new("/docs").url("/openapi.json", openapi()))
        .fallback(async || ApiError::not_found("this route does not exist"))
        .method_not_allowed_fallback(async || ApiError::method_not_allowed())
        .layer(middleware::from_fn_with_state(
            host.map(Arc::from),
            only_known_hosts,
        ))
        .merge(metrics.with_state(supervisor))
        .layer(middleware::map_response(protected))
        .layer(middleware::from_fn(measure_http))
        .layer(TraceLayer::new_for_http())
}

/// Tells browsers and proxies to keep nothing, and never to show an answer inside another
/// site, nor as something else than what it is.
async fn protected(mut response: Response) -> Response {
    for (name, value) in [
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::REFERRER_POLICY, "no-referrer"),
    ] {
        let value = HeaderValue::from_static(value);
        response.headers_mut().insert(name, value);
    }
    response
}

/// Rejects requests without the token.
async fn authenticated(
    State(token): State<Arc<Secret>>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let sent = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "));

    match sent {
        Some(sent) if token.matches(sent) => Ok(next.run(request).await),
        _ => Err(ApiError::unauthorized()),
    }
}

/// Remembers that the human is there. Apps refresh what they show and look for updates by
/// themselves: only what changes something counts, and the version, asked when an app starts.
async fn seen(
    State(supervisor): State<Shared>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let path = request.uri().path();
    let is_human = match path {
        "/v1/version" => true,
        // Apps tell by themselves that they are there.
        _ => !request.method().is_safe() && !path.starts_with("/v1/computers/"),
    };
    if is_human {
        blocking(supervisor, |supervisor| {
            supervisor.saw_human();
            Ok(())
        })
        .await?;
    }
    Ok(next.run(request).await)
}

/// The store only accepts times that fit.
fn timestamp(time: SystemTime) -> Timestamp {
    Timestamp::try_from(time).unwrap_or(Timestamp::MAX)
}

/// The store has nothing before the epoch.
fn system_time(time: Timestamp) -> SystemTime {
    SystemTime::try_from(time.max(Timestamp::UNIX_EPOCH)).unwrap_or(SystemTime::UNIX_EPOCH)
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
