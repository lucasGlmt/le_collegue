use axum::extract::State;
use axum::http::StatusCode;
use protocol::{ErrorBody, HistoryPage, Project, ProjectName};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::error::ApiError;
use super::extract::{Json, Path, Query};
use super::missions::schema::{Page, activity};
use super::{Shared, blocking, timestamp};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(routes!(list, create))
        .routes(routes!(get, delete))
        .routes(routes!(rename))
        .routes(routes!(history))
}

pub(super) fn project((overview, folder): (store::ProjectOverview, Option<String>)) -> Project {
    Project {
        folder,
        id: overview.project.id,
        name: overview.project.name,
        created_at: timestamp(overview.created_at),
        updated_at: timestamp(overview.updated_at),
        history_len: overview.history_len,
    }
}

/// List projects
///
/// The latest active first. Colleagues open them by themselves when their work needs
/// one.
#[utoipa::path(
    get,
    path = "/",
    tag = "projects",
    operation_id = "list_projects",
    responses((status = OK, body = Vec<Project>))
)]
async fn list(State(supervisor): State<Shared>) -> Result<axum::Json<Vec<Project>>, ApiError> {
    let projects = blocking(supervisor, |supervisor| supervisor.projects()).await?;
    Ok(axum::Json(projects.into_iter().map(project).collect()))
}

/// Create a project
///
/// Colleagues join it when their work needs it, or when it is named, as in `/Report`.
#[utoipa::path(
    post,
    path = "/",
    tag = "projects",
    operation_id = "create_project",
    request_body = ProjectName,
    responses(
        (status = CREATED, body = Project),
        (status = CONFLICT, description = "Another project has this name", body = ErrorBody),
        (status = UNPROCESSABLE_ENTITY, description = "Invalid name", body = ErrorBody),
    )
)]
async fn create(
    State(supervisor): State<Shared>,
    Json(ProjectName { name }): Json<ProjectName>,
) -> Result<(StatusCode, axum::Json<Project>), ApiError> {
    let created = blocking(supervisor, move |supervisor| {
        supervisor.create_project(&name)
    })
    .await?;
    Ok((StatusCode::CREATED, axum::Json(project(created))))
}

/// Rename a project
///
/// Its folder keeps its name, as messages may refer to its files.
#[utoipa::path(
    put,
    path = "/{id}/name",
    tag = "projects",
    operation_id = "rename_project",
    params(("id" = Uuid, Path, description = "Id of the project")),
    request_body = ProjectName,
    responses(
        (status = OK, body = Project),
        (status = NOT_FOUND, description = "Unknown project", body = ErrorBody),
        (status = CONFLICT, description = "Another project has this name", body = ErrorBody),
        (status = UNPROCESSABLE_ENTITY, description = "Invalid name", body = ErrorBody),
    )
)]
async fn rename(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Json(ProjectName { name }): Json<ProjectName>,
) -> Result<axum::Json<Project>, ApiError> {
    let renamed = blocking(supervisor, move |supervisor| {
        supervisor.rename_project(id, &name)
    })
    .await?;
    Ok(axum::Json(project(renamed)))
}

/// Get a project
#[utoipa::path(
    get,
    path = "/{id}",
    tag = "projects",
    operation_id = "get_project",
    params(("id" = Uuid, Path, description = "Id of the project")),
    responses(
        (status = OK, body = Project),
        (status = NOT_FOUND, description = "Unknown project", body = ErrorBody),
    )
)]
async fn get(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
) -> Result<axum::Json<Project>, ApiError> {
    let overview = blocking(supervisor, move |supervisor| supervisor.project(id)).await?;
    Ok(axum::Json(project(overview)))
}

/// Read the history of a project
///
/// Who did what in it, oldest first, by pages. It is deduced from what colleagues really
/// did: only `noted` is what they say about it.
#[utoipa::path(
    get,
    path = "/{id}/history",
    tag = "projects",
    operation_id = "get_project_history",
    params(("id" = Uuid, Path, description = "Id of the project"), Page),
    responses(
        (status = OK, body = HistoryPage),
        (status = NOT_FOUND, description = "Unknown project", body = ErrorBody),
    )
)]
async fn history(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Query(page): Query<Page>,
) -> Result<axum::Json<HistoryPage>, ApiError> {
    let (from, limit) = (page.from(), page.limit());
    let mut history = blocking(supervisor, move |supervisor| {
        // One more, to know whether there is a next page.
        supervisor.project_history(id, from, limit + 1)
    })
    .await?;
    let next = (history.len() > limit).then_some(from + limit);
    history.truncate(limit);
    let activities = history.into_iter().zip(from..);
    Ok(axum::Json(HistoryPage {
        activities: activities
            .map(|(line, position)| activity(line, position))
            .collect(),
        next,
    }))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct Deletion {
    /// Whether to delete its folder too, with the documents and the copies of the sources.
    #[serde(default)]
    files: bool,
}

/// Delete a project
///
/// With its history, for good, and with its folder if asked. The other files, the missions
/// and their journals are kept.
#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "projects",
    operation_id = "delete_project",
    params(("id" = Uuid, Path, description = "Id of the project"), Deletion),
    responses(
        (status = NO_CONTENT, description = "Deleted"),
        (status = NOT_FOUND, description = "Unknown project", body = ErrorBody),
    )
)]
async fn delete(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Query(Deletion { files }): Query<Deletion>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| {
        supervisor.delete_project(id, files)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
