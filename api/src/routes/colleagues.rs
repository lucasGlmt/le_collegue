use axum::extract::State;
use axum::http::StatusCode;
use protocol::{Colleague, ErrorBody, NewColleague};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::Json;
use super::missions::schema::mission;
use super::{Shared, blocking};
use crate::ColleagueView;

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(routes!(list, create))
}

fn describe(view: ColleagueView) -> Colleague {
    Colleague {
        id: view.colleague.id(),
        name: view.colleague.name().into(),
        conversation: mission(&view.conversation),
    }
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
    Ok(axum::Json(colleagues.into_iter().map(describe).collect()))
}

/// Create a colleague
///
/// One can write to it at once, in its conversation.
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
    Ok((StatusCode::CREATED, axum::Json(describe(colleague))))
}
