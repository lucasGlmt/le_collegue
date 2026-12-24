use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use protocol::{ErrorBody, FileMove, MAX_FILE};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::{Json, Query};
use super::{Shared, blocking};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(routes!(file, save, delete))
        .routes(routes!(rename))
        .layer(DefaultBodyLimit::max(MAX_FILE))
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

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct NewFile {
    /// Relative to the workspace. Its folders are created.
    #[param(example = "reports/january.pdf")]
    path: String,
    /// Whether to replace the file that has this path, if there is one.
    #[serde(default)]
    replace: bool,
}

/// Send a file to the workspace
///
/// The body is its content, of 20 MiB at most. Colleagues are told about those in the
/// directory `ressources` of the folder of their project: they can read texts, PDF files,
/// Word and Excel documents.
#[utoipa::path(
    put,
    path = "/",
    tag = "files",
    operation_id = "save_file",
    params(NewFile),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses(
        (status = NO_CONTENT, description = "Saved"),
        (status = CONFLICT, body = ErrorBody, description = "There is already a file, or the server writes it"),
        (status = PAYLOAD_TOO_LARGE, body = ErrorBody, description = "It is too big"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "Invalid path"),
    )
)]
async fn save(
    State(supervisor): State<Shared>,
    Query(NewFile { path, replace }): Query<NewFile>,
    content: Result<Bytes, BytesRejection>,
) -> Result<StatusCode, ApiError> {
    let content = content?;
    blocking(supervisor, move |supervisor| {
        supervisor.save_file(&path, &content, replace)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Delete a file or a folder
///
/// For good, with all that the folder holds. The folder of a project is deleted with it.
#[utoipa::path(
    delete,
    path = "/",
    tag = "files",
    operation_id = "delete_file",
    params(FilePath),
    responses(
        (status = NO_CONTENT, description = "Deleted"),
        (status = NOT_FOUND, body = ErrorBody, description = "It does not exist"),
        (status = CONFLICT, body = ErrorBody, description = "It is the folder of a project"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "Invalid path"),
    )
)]
async fn delete(
    State(supervisor): State<Shared>,
    Query(FilePath { path }): Query<FilePath>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| supervisor.delete_file(&path)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Move or rename a file or a folder
///
/// It never replaces anything. The folder of a project can't be moved.
#[utoipa::path(
    post,
    path = "/move",
    tag = "files",
    operation_id = "move_file",
    request_body = FileMove,
    responses(
        (status = NO_CONTENT, description = "Moved"),
        (status = NOT_FOUND, body = ErrorBody, description = "It does not exist"),
        (status = CONFLICT, body = ErrorBody, description = "There is already something there, or the server writes it"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "Invalid path"),
    )
)]
async fn rename(
    State(supervisor): State<Shared>,
    Json(FileMove { from, to }): Json<FileMove>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| {
        supervisor.move_file(&from, &to)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
