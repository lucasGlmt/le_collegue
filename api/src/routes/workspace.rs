use axum::extract::State;
use axum::http::StatusCode;
use protocol::{ErrorBody, Folder, FolderEntry};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::Query;
use super::projects::project;
use super::{Shared, blocking, timestamp};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(routes!(folder, create))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct FolderPath {
    /// Relative to the workspace, which is shown without it.
    #[param(example = "reports")]
    #[serde(default)]
    path: String,
}

/// List a folder of the workspace
///
/// Its folders and its files, with the colleague who made each file. Hidden files and
/// links are left out. The content of files is given by `/v1/files`.
#[utoipa::path(
    get,
    path = "/",
    tag = "files",
    operation_id = "list_folder",
    params(FolderPath),
    responses(
        (status = OK, body = Folder),
        (status = NOT_FOUND, body = ErrorBody, description = "It does not exist or can't be read")
    )
)]
async fn folder(
    State(supervisor): State<Shared>,
    Query(FolderPath { path }): Query<FolderPath>,
) -> Result<axum::Json<Folder>, ApiError> {
    let view = blocking(supervisor, move |supervisor| supervisor.folder(&path)).await?;
    let entries = view.entries.into_iter().map(|entry| FolderEntry {
        name: entry.name,
        path: entry.path,
        size: entry.size,
        modified_at: timestamp(entry.modified),
        colleague_id: entry.owner,
    });
    Ok(axum::Json(Folder {
        entries: entries.collect(),
        path: view.path,
        project: view.project.map(project),
        projects: view.projects.into_iter().map(project).collect(),
        omitted: view.omitted,
    }))
}

/// Create a folder of the workspace
///
/// With those that lead to it.
#[utoipa::path(
    put,
    path = "/",
    tag = "files",
    operation_id = "create_folder",
    params(FolderPath),
    responses(
        (status = NO_CONTENT, description = "Created"),
        (status = CONFLICT, body = ErrorBody, description = "There is already something there"),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "Invalid path"),
    )
)]
async fn create(
    State(supervisor): State<Shared>,
    Query(FolderPath { path }): Query<FolderPath>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| {
        supervisor.create_folder(&path)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
