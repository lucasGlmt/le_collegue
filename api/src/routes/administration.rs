use axum::extract::State;
use protocol::{Administration, AutoLeave, BlockedCommands, Budget, ErrorBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::Json;
use super::{Shared, blocking};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(routes!(get))
        .routes(routes!(set_auto_leave))
        .routes(routes!(set_budget))
        .routes(routes!(block_commands))
}

/// Get how agents are set up and what they cost
///
/// Months and days are those of the server's time zone.
#[utoipa::path(
    get,
    path = "/",
    tag = "administration",
    operation_id = "get_administration",
    responses((status = OK, body = Administration))
)]
async fn get(State(supervisor): State<Shared>) -> Result<axum::Json<Administration>, ApiError> {
    let administration = blocking(supervisor, |supervisor| supervisor.administration()).await?;
    Ok(axum::Json(administration))
}

/// Choose when all colleagues go on leave by themselves
///
/// After this number of days without any action of the human: nothing written, changed or
/// read, and no app that connects. They decide nothing until the human writes to one of them.
#[utoipa::path(
    put,
    path = "/auto-leave",
    tag = "administration",
    operation_id = "set_auto_leave",
    request_body = AutoLeave,
    responses(
        (status = OK, body = AutoLeave),
        (status = UNPROCESSABLE_ENTITY, description = "Invalid number of days", body = ErrorBody),
    )
)]
async fn set_auto_leave(
    State(supervisor): State<Shared>,
    Json(new): Json<AutoLeave>,
) -> Result<axum::Json<AutoLeave>, ApiError> {
    let saved = blocking(supervisor, move |supervisor| supervisor.set_auto_leave(new)).await?;
    Ok(axum::Json(saved))
}

/// Limit what all colleagues spend together
///
/// Each month. The human is alerted once before that, and again once it is spent: colleagues
/// then do nothing until the next month. If they were stopped by the previous limit, they go
/// on at once unless they are over the new one.
#[utoipa::path(
    put,
    path = "/budget",
    tag = "administration",
    operation_id = "set_budget",
    request_body = Budget,
    responses(
        (status = OK, body = Budget),
        (status = UNPROCESSABLE_ENTITY, description = "Invalid percentage", body = ErrorBody),
        (status = CONFLICT, description = "The price of a model is not known", body = ErrorBody),
    )
)]
async fn set_budget(
    State(supervisor): State<Shared>,
    Json(new): Json<Budget>,
) -> Result<axum::Json<Budget>, ApiError> {
    let saved = blocking(supervisor, move |supervisor| supervisor.set_budget(new)).await?;
    Ok(axum::Json(saved))
}

/// Choose the commands that can't be run on computers
///
/// Even if the human approves them. This replaces the whole list. It stops mistakes, not all
/// ways to hide a command.
#[utoipa::path(
    put,
    path = "/blocked-commands",
    tag = "administration",
    operation_id = "block_commands",
    request_body = BlockedCommands,
    responses(
        (status = OK, body = BlockedCommands),
        (status = UNPROCESSABLE_ENTITY, description = "Invalid command", body = ErrorBody),
    )
)]
async fn block_commands(
    State(supervisor): State<Shared>,
    Json(new): Json<BlockedCommands>,
) -> Result<axum::Json<BlockedCommands>, ApiError> {
    let commands = blocking(supervisor, move |supervisor| {
        supervisor.block_commands(&new.commands)
    })
    .await?;
    Ok(axum::Json(BlockedCommands { commands }))
}
