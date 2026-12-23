use axum::http::StatusCode;

/// Tell whether the server is up
#[utoipa::path(
    get,
    path = "/health",
    tag = "health",
    security(()),
    responses((status = NO_CONTENT, description = "The server is up"))
)]
pub(super) async fn health() -> StatusCode {
    StatusCode::NO_CONTENT
}
