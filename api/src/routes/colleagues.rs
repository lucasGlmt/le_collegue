use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::error::{ApiError, ErrorBody};
use super::extract::Json;
use super::{Shared, blocking};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(routes!(list, create))
}

/// An agent, to which missions are given.
#[derive(Serialize, ToSchema)]
struct Colleague {
    id: Uuid,
    #[schema(example = "Ada")]
    name: String,
}

impl From<engine::Colleague> for Colleague {
    fn from(colleague: engine::Colleague) -> Self {
        Self {
            id: colleague.id(),
            name: colleague.name().into(),
        }
    }
}

#[derive(Deserialize, ToSchema)]
struct NewColleague {
    /// Can't be blank.
    #[schema(example = "Ada")]
    name: String,
}

/// List colleagues
///
/// Oldest first.
#[utoipa::path(
    get,
    path = "/",
    tag = "colleagues",
    operation_id = "list_colleagues",
    responses((status = OK, body = Vec<Colleague>))
)]
async fn list(State(supervisor): State<Shared>) -> Result<axum::Json<Vec<Colleague>>, ApiError> {
    let colleagues = blocking(supervisor, |supervisor| supervisor.colleagues()).await?;
    Ok(axum::Json(colleagues.into_iter().map(Into::into).collect()))
}

/// Create a colleague
#[utoipa::path(
    post,
    path = "/",
    tag = "colleagues",
    operation_id = "create_colleague",
    request_body = NewColleague,
    responses(
        (status = CREATED, body = Colleague),
        (status = UNPROCESSABLE_ENTITY, description = "Invalid colleague", body = ErrorBody),
    )
)]
async fn create(
    State(supervisor): State<Shared>,
    Json(new): Json<NewColleague>,
) -> Result<(StatusCode, axum::Json<Colleague>), ApiError> {
    let colleague = blocking(supervisor, move |supervisor| {
        supervisor.create_colleague(&new.name)
    })
    .await?;
    Ok((StatusCode::CREATED, axum::Json(colleague.into())))
}
