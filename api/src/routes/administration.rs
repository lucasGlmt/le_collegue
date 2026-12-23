use axum::extract::State;
use protocol::Administration;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::{Shared, blocking};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(routes!(get))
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
