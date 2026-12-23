use std::io;
use std::sync::Arc;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Request, State};
use axum::http::uri::Authority;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use serde::Deserialize;
use server::{is_local_host, requested_host};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

use crate::Config;
use crate::proxy::Api;
use crate::sessions::{LoginError, Sessions};

const COOKIE: &str = "le_collegue_session";

/// Only what comes from this server can run in the page or be displayed. Styles
/// are an exception, as MUI writes them in the page.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; \
     img-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'self'; \
     frame-ancestors 'none'";

struct App {
    sessions: Sessions,
    api: Api,
}

/// The whole app:
///
/// - `/session`: open one with `POST {"password"}`, close it with `DELETE`, or
///   check it with `GET`;
/// - `/api/v1/*`: the routes `/v1/*` of the API, for those who have a session;
/// - anything else: the web app.
///
/// # Errors
///
/// If the web app is not built.
pub fn router(config: &Config) -> io::Result<Router> {
    let index = config.web.join("index.html");
    if !index.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "{} not found: build the web app with `npm --prefix admin/web run build`",
                index.display()
            ),
        ));
    }
    let api = Api::new(config.api_address, config.api_token.clone()).map_err(io::Error::other)?;
    let app = Arc::new(App {
        sessions: Sessions::new(config.password.clone()),
        api,
    });

    let private = Router::new()
        .route("/session", get(async || StatusCode::NO_CONTENT))
        .route("/api/{*path}", any(forward))
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&app),
            authenticated,
        ));
    let public = Router::new().route("/session", axum::routing::post(log_in).delete(log_out));

    Ok(private
        .merge(public)
        .with_state(app)
        // Its pages have addresses that are not files.
        .fallback_service(ServeDir::new(&config.web).fallback(ServeFile::new(index)))
        .layer(middleware::from_fn(same_origin))
        .layer(middleware::from_fn_with_state(
            config.host.clone(),
            only_known_hosts,
        ))
        .layer(middleware::from_fn(protect_page))
        .layer(TraceLayer::new_for_http()))
}

#[derive(Deserialize)]
struct Login {
    password: String,
}

async fn log_in(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    login: Result<Json<Login>, JsonRejection>,
) -> Response {
    let Ok(Json(login)) = login else {
        return server::error(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            "expected a JSON object with a password",
        );
    };
    match app.sessions.open(&login.password, Instant::now()) {
        Ok(id) => {
            // Safari refuses `Secure` on local addresses, which are not encrypted.
            let secure = if scheme(&headers) == "https" {
                "; Secure"
            } else {
                ""
            };
            let cookie = format!("{COOKIE}={id}; Path=/; HttpOnly; SameSite=Strict{secure}");
            (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
        }
        Err(LoginError::WrongPassword) => {
            tracing::warn!("wrong password");
            server::error(
                StatusCode::UNAUTHORIZED,
                "wrong_password",
                "the password is wrong",
            )
        }
        Err(LoginError::TooManyFailures) => server::error(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_failures",
            "too many wrong passwords: retry in a minute",
        ),
    }
}

async fn log_out(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    for id in session_ids(&headers) {
        app.sessions.close(id);
    }
    let cookie = format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0");
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}

async fn forward(
    State(app): State<Arc<App>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = uri.path_and_query().map_or("", |path| path.as_str());
    let path = path.strip_prefix("/api").unwrap_or_default();
    let content_type = headers.get(header::CONTENT_TYPE).cloned();
    app.api.forward(method, path, content_type, body).await
}

/// Rejects requests without an open session.
async fn authenticated(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let now = Instant::now();
    if session_ids(request.headers()).any(|id| app.sessions.is_open(id, now)) {
        return next.run(request).await;
    }
    server::error(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "there is no open session",
    )
}

fn session_ids(headers: &HeaderMap) -> impl Iterator<Item = &str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .filter_map(|cookie| cookie.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

/// Rejects requests made through another name than the one of the app or a local
/// one, see [`server::only_local_hosts`].
async fn only_known_hosts(
    State(known): State<Option<String>>,
    request: Request,
    next: Next,
) -> Response {
    match requested_host(&request) {
        Some(host) if is_local_host(&host) || Some(&host) == known.as_ref() => {
            next.run(request).await
        }
        _ => server::forbidden_host(),
    }
}

/// How browsers reach this server: a domain must be encrypted, by a proxy.
fn scheme(headers: &HeaderMap) -> &'static str {
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok());
    let name = host.and_then(|host| host.parse::<Authority>().ok());
    match name {
        Some(name) if !is_local_host(name.host()) => "https",
        _ => "http",
    }
}

/// Rejects changes asked by the pages of other sites, to which browsers may add
/// the cookie of the session: `SameSite` does not tell ports apart.
async fn same_origin(request: Request, next: Next) -> Response {
    let headers = request.headers();
    let accepted = match (headers.get(header::ORIGIN), headers.get(header::HOST)) {
        _ if request.method().is_safe() => true,
        // Browsers always send the origin of such requests.
        (None, _) => true,
        (Some(origin), Some(host)) => {
            let expected = [scheme(headers).as_bytes(), b"://", host.as_bytes()].concat();
            origin.as_bytes() == expected
        }
        _ => false,
    };
    if accepted {
        return next.run(request).await;
    }
    server::error(
        StatusCode::FORBIDDEN,
        "forbidden_origin",
        "this request comes from another site",
    )
}

/// Tells browsers to restrict what the page can do, and who can display it.
async fn protect_page(request: Request, next: Next) -> Response {
    let is_file = !["/api/", "/session"]
        .iter()
        .any(|path| request.uri().path().starts_with(path));
    let mut response = next.run(request).await;

    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        // Files are checked at each use, not to keep an old version.
        (
            header::CACHE_CONTROL,
            if is_file { "no-cache" } else { "no-store" },
        ),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}
