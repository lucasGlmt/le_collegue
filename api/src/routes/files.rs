use axum::extract::State;
use axum::http::header;
use axum::response::IntoResponse;
use protocol::ErrorBody;
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::Query;
use super::{Shared, blocking};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(routes!(file))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct FilePath {
    /// Relative to the workspace.
    #[param(example = "reports/january.pdf")]
    path: String,
}

/// Get a file of the workspace
///
/// Messages of agents name them in blocks of code whose language is `file`.
#[utoipa::path(
    get,
    path = "/",
    tag = "files",
    operation_id = "get_file",
    params(FilePath),
    responses(
        (status = OK, body = Vec<u8>, content_type = "application/octet-stream"),
        (status = NOT_FOUND, body = ErrorBody, description = "It does not exist or can't be read")
    )
)]
async fn file(
    State(supervisor): State<Shared>,
    Query(FilePath { path }): Query<FilePath>,
) -> Result<impl IntoResponse, ApiError> {
    let content = blocking(supervisor, move |supervisor| supervisor.file(&path)).await?;
    // Agents write them: browsers must never show them as pages of this server.
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream"),
        (header::CONTENT_DISPOSITION, "attachment"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    Ok((headers, content))
}
