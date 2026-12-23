use axum::extract::State;
use axum::http::StatusCode;
use protocol::{ErrorBody, PluginTest, PluginValues};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::{Json, Path};
use super::{Shared, blocking};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(routes!(set_up, remove))
        .routes(routes!(test))
}

/// Fill in the settings of a plugin and start it
///
/// All values are required. They can't be read afterwards.
#[utoipa::path(
    put,
    path = "/{id}",
    tag = "administration",
    operation_id = "set_up_plugin",
    params(("id" = String, Path, example = "telegram")),
    request_body = PluginValues,
    responses(
        (status = NO_CONTENT),
        (status = NOT_FOUND, body = ErrorBody),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "Something is missing")
    )
)]
async fn set_up(
    State(supervisor): State<Shared>,
    Path(id): Path<String>,
    Json(PluginValues { values }): Json<PluginValues>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| {
        supervisor.set_up_plugin(&id, values)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Stop a plugin and forget its settings
#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "administration",
    operation_id = "remove_plugin",
    params(("id" = String, Path, example = "telegram")),
    responses(
        (status = NO_CONTENT),
        (status = NOT_FOUND, body = ErrorBody)
    )
)]
async fn remove(
    State(supervisor): State<Shared>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| supervisor.remove_plugin(&id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Check that a plugin works
///
/// Without any value, it uses its current settings. Otherwise, the values are not
/// kept.
#[utoipa::path(
    post,
    path = "/{id}/test",
    tag = "administration",
    operation_id = "test_plugin",
    params(("id" = String, Path, example = "telegram")),
    request_body = PluginValues,
    responses(
        (status = OK, body = PluginTest),
        (status = NOT_FOUND, body = ErrorBody),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "Something is missing"),
        (status = BAD_GATEWAY, body = ErrorBody, description = "It does not work")
    )
)]
async fn test(
    State(supervisor): State<Shared>,
    Path(id): Path<String>,
    Json(PluginValues { values }): Json<PluginValues>,
) -> Result<axum::Json<PluginTest>, ApiError> {
    let text = blocking(supervisor, move |supervisor| {
        supervisor.test_plugin(&id, values)
    })
    .await?;
    Ok(axum::Json(PluginTest { text }))
}
