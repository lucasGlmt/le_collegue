use axum::extract::State;
use axum::http::StatusCode;
use protocol::{ClaimedCommand, CommandClaim, CommandOutcome, Computer, ErrorBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::error::ApiError;
use super::extract::{Json, Path};
use super::{Shared, blocking};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(routes!(offer, withdraw))
        .routes(routes!(claim))
        .routes(routes!(finish))
}

/// Let agents ask to run commands on a computer
///
/// To be repeated each minute: this is forgotten after some minutes. The id is chosen by the
/// client.
#[utoipa::path(
    put,
    path = "/{id}",
    tag = "computers",
    operation_id = "offer_computer",
    params(("id" = Uuid, Path)),
    request_body = Computer,
    responses((status = NO_CONTENT))
)]
async fn offer(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Json(computer): Json<Computer>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| {
        supervisor.offer_computer(id, computer);
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// No longer let agents run commands on a computer
#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "computers",
    operation_id = "withdraw_computer",
    params(("id" = Uuid, Path)),
    responses((status = NO_CONTENT))
)]
async fn withdraw(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| {
        supervisor.withdraw_computer(id);
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Take a command that was just approved, to run it
///
/// A client must only ask for a command that the human approved in it, on this computer: the
/// server never says what to run. It is given once, some moments after its approval.
#[utoipa::path(
    post,
    path = "/claims",
    tag = "computers",
    operation_id = "claim_command",
    request_body = CommandClaim,
    responses((status = OK, body = ClaimedCommand))
)]
async fn claim(
    State(supervisor): State<Shared>,
    Json(claim): Json<CommandClaim>,
) -> Result<axum::Json<ClaimedCommand>, ApiError> {
    let id = blocking(supervisor, move |supervisor| {
        Ok(supervisor.claim_command(claim.mission_id, &claim.command))
    })
    .await?;
    Ok(axum::Json(ClaimedCommand { id }))
}

/// Give the result of a command
#[utoipa::path(
    put,
    path = "/commands/{id}",
    tag = "computers",
    operation_id = "finish_command",
    params(("id" = Uuid, Path)),
    request_body = CommandOutcome,
    responses(
        (status = NO_CONTENT),
        (status = NOT_FOUND, description = "Nobody waits for it anymore", body = ErrorBody),
    )
)]
async fn finish(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Json(outcome): Json<CommandOutcome>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| {
        supervisor.finish_command(id, outcome)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
