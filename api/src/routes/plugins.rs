use axum::extract::State;
use axum::http::StatusCode;
use protocol::{AccountDetails, ErrorBody, NewAccount, PluginTest, PluginValues, ToolChoice};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::{Json, Path};
use super::{Shared, blocking};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(routes!(set_up, remove))
        .routes(routes!(test))
        .routes(routes!(add_account))
        .routes(routes!(change_account))
        .routes(routes!(choose_tools))
}

/// Fill in the settings of a plugin and start it
///
/// The id is the one of an account, or of a plugin to add its first account.
/// Values are required, unless their setting is optional. They can't be read afterwards.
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

/// Stop an account of a plugin and forget its settings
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

/// Add an account to a plugin and start it
///
/// All colleagues can use it.
#[utoipa::path(
    post,
    path = "/{id}/accounts",
    tag = "administration",
    operation_id = "add_account",
    params(("id" = String, Path, description = "Id of the plugin", example = "google-calendar")),
    request_body = NewAccount,
    responses(
        (status = NO_CONTENT),
        (status = NOT_FOUND, body = ErrorBody),
        (
            status = UNPROCESSABLE_ENTITY,
            body = ErrorBody,
            description = "Something is missing, the name is taken or there can be only one"
        )
    )
)]
async fn add_account(
    State(supervisor): State<Shared>,
    Path(id): Path<String>,
    Json(new): Json<NewAccount>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| {
        supervisor.add_account(&id, new)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Rename an account and choose who can use it
///
/// Its settings do not change. This takes effect at once.
#[utoipa::path(
    put,
    path = "/{id}/details",
    tag = "administration",
    operation_id = "change_account",
    params(("id" = String, Path, description = "Id of the account", example = "google-calendar")),
    request_body = AccountDetails,
    responses(
        (status = NO_CONTENT),
        (status = NOT_FOUND, body = ErrorBody),
        (
            status = UNPROCESSABLE_ENTITY,
            body = ErrorBody,
            description = "Unknown colleague, or the name is taken"
        )
    )
)]
async fn change_account(
    State(supervisor): State<Shared>,
    Path(id): Path<String>,
    Json(new): Json<AccountDetails>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| {
        supervisor.change_account(&id, new)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Choose the tools of an account that colleagues can use
///
/// They see none until then. This takes effect at once.
#[utoipa::path(
    put,
    path = "/{id}/tools",
    tag = "administration",
    operation_id = "choose_tools",
    params(("id" = String, Path, description = "Id of the account", example = "mcp__github")),
    request_body = ToolChoice,
    responses(
        (status = NO_CONTENT),
        (status = NOT_FOUND, body = ErrorBody),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "Unknown tool")
    )
)]
async fn choose_tools(
    State(supervisor): State<Shared>,
    Path(id): Path<String>,
    Json(new): Json<ToolChoice>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| {
        supervisor.choose_tools(&id, &new.tools)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Check that a plugin works
///
/// The id is the one of an account, or of a plugin to try values.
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
