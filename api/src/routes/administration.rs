use axum::extract::State;
use protocol::{Administration, AutoLeave, ErrorBody};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::Json;
use super::{Shared, blocking};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(routes!(get))
        .routes(routes!(set_auto_leave))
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
