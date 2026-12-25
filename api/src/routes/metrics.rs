use axum::extract::State;
use axum::http::header;
use axum::response::IntoResponse;

use super::error::ApiError;
use super::{Shared, blocking};
use crate::metrics::render;

/// Read the metrics of the server
///
/// In the text format of Prometheus: memory, time taken by the API and by models, tokens,
/// cost and missions.
#[utoipa::path(
    get,
    path = "/metrics",
    tag = "health",
    responses((status = OK, body = String, content_type = "text/plain"))
)]
pub(super) async fn metrics(
    State(supervisor): State<Shared>,
) -> Result<impl IntoResponse, ApiError> {
    let metrics = blocking(supervisor, render).await?;
    Ok(([(header::CONTENT_TYPE, prometheus::TEXT_FORMAT)], metrics))
}
