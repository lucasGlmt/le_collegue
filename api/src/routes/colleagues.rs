use axum::extract::State;
use axum::http::StatusCode;
use protocol::{
    Cap, Colleague, ErrorBody, Instructions, Leave, ModelChoice, NewColleague, ReadMark, Round,
};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::{Json, Path};
use super::missions::schema::mission;
use super::{Shared, blocking, system_time};
use crate::ColleagueView;
use uuid::Uuid;

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(routes!(list, create))
        .routes(routes!(delete))
        .routes(routes!(instruct))
        .routes(routes!(set_cap))
        .routes(routes!(set_round))
        .routes(routes!(start_leave, end_leave))
        .routes(routes!(set_model))
        .routes(routes!(mark_read))
}

const _: () = assert!(protocol::MAX_INSTRUCTIONS == engine::MAX_INSTRUCTIONS);
const _: () = assert!(
    protocol::MAX_NOTES == engine::memory::MAX_NOTES
        && protocol::MAX_NOTE_TITLE == engine::memory::MAX_TITLE
        && protocol::MAX_NOTE_TEXT == engine::memory::MAX_TEXT
);

fn describe(view: ColleagueView) -> Colleague {
    Colleague {
        id: view.colleague.id(),
        name: view.colleague.name().into(),
        instructions: view.colleague.instructions().into(),
        round: view.round,
        leave: view.leave,
        model: view.model,
        unread: view.unread,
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
        supervisor.create_colleague(&new.name, &new.instructions, new.model.as_deref())
    })
    .await?;
    Ok((StatusCode::CREATED, axum::Json(describe(colleague))))
}

/// Instruct a colleague
///
/// Replaces its role and how to behave, in its conversation and all its
/// missions. It follows them from its next decision, without being woken up.
#[utoipa::path(
    put,
    path = "/{id}/instructions",
    tag = "colleagues",
    operation_id = "instruct_colleague",
    params(("id" = Uuid, Path, description = "Id of the colleague")),
    request_body = Instructions,
    responses(
        (status = OK, body = Colleague),
        (
            status = UNPROCESSABLE_ENTITY,
            description = "Unknown colleague, or instructions too long",
            body = ErrorBody
        ),
    )
)]
async fn instruct(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Json(new): Json<Instructions>,
) -> Result<axum::Json<Colleague>, ApiError> {
    let colleague = blocking(supervisor, move |supervisor| {
        supervisor.instruct(id, &new.instructions)
    })
    .await?;
    Ok(axum::Json(describe(colleague)))
}

/// Limit what a colleague spends
///
/// Each month, in its conversation and all its missions. If it was stopped by the
/// previous limit, it goes on at once unless it is over the new one.
#[utoipa::path(
    put,
    path = "/{id}/cap",
    tag = "colleagues",
    operation_id = "limit_colleague",
    params(("id" = Uuid, Path, description = "Id of the colleague")),
    request_body = Cap,
    responses(
        (status = OK, body = Cap),
        (status = UNPROCESSABLE_ENTITY, description = "Unknown colleague", body = ErrorBody),
        (status = CONFLICT, description = "The price of the model is not known", body = ErrorBody),
    )
)]
async fn set_cap(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Json(cap): Json<Cap>,
) -> Result<axum::Json<Cap>, ApiError> {
    let cap = blocking(supervisor, move |supervisor| supervisor.set_cap(id, cap)).await?;
    Ok(axum::Json(cap))
}

/// Choose when a colleague makes its daily round
///
/// From Monday to Friday, it then looks by itself at what could help the human. It only
/// reads, and writes a single message if it has something to propose. If the time has
/// passed today, it starts on the next day.
#[utoipa::path(
    put,
    path = "/{id}/round",
    tag = "colleagues",
    operation_id = "schedule_round",
    params(("id" = Uuid, Path, description = "Id of the colleague")),
    request_body = Round,
    responses(
        (status = OK, body = Colleague),
        (status = UNPROCESSABLE_ENTITY, description = "Unknown colleague", body = ErrorBody),
    )
)]
async fn set_round(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Json(round): Json<Round>,
) -> Result<axum::Json<Colleague>, ApiError> {
    let colleague = blocking(supervisor, move |supervisor| {
        supervisor.set_round(id, round.at)
    })
    .await?;
    Ok(axum::Json(describe(colleague)))
}

/// Put a colleague on leave
///
/// It decides nothing, in its conversation and all its missions, until the day it is back
/// or until its leave is ended. If it is busy, it stops after its current step. It reads
/// what is written in its conversation once back, but gets no message of the general channel.
#[utoipa::path(
    put,
    path = "/{id}/leave",
    tag = "colleagues",
    operation_id = "start_leave",
    params(("id" = Uuid, Path, description = "Id of the colleague")),
    request_body = Leave,
    responses(
        (status = OK, body = Colleague),
        (
            status = UNPROCESSABLE_ENTITY,
            description = "Unknown colleague, or it would already be back",
            body = ErrorBody
        ),
    )
)]
async fn start_leave(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Json(leave): Json<Leave>,
) -> Result<axum::Json<Colleague>, ApiError> {
    let colleague = blocking(supervisor, move |supervisor| {
        supervisor.set_leave(id, Some(leave))
    })
    .await?;
    Ok(axum::Json(describe(colleague)))
}

/// End the leave of a colleague
///
/// It goes on at once with what it was doing. This changes nothing if it is not on leave.
#[utoipa::path(
    delete,
    path = "/{id}/leave",
    tag = "colleagues",
    operation_id = "end_leave",
    params(("id" = Uuid, Path, description = "Id of the colleague")),
    responses(
        (status = OK, body = Colleague),
        (status = UNPROCESSABLE_ENTITY, description = "Unknown colleague", body = ErrorBody),
    )
)]
async fn end_leave(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
) -> Result<axum::Json<Colleague>, ApiError> {
    let colleague = blocking(supervisor, move |supervisor| supervisor.set_leave(id, None)).await?;
    Ok(axum::Json(describe(colleague)))
}

/// Choose the model that a colleague usually relies on
///
/// In its conversation and all its missions, except those that have their own model. It does
/// from its next decision, without being woken up.
#[utoipa::path(
    put,
    path = "/{id}/model",
    tag = "colleagues",
    operation_id = "choose_colleague_model",
    params(("id" = Uuid, Path, description = "Id of the colleague")),
    request_body = ModelChoice,
    responses(
        (status = OK, body = Colleague),
        (
            status = UNPROCESSABLE_ENTITY,
            description = "Unknown colleague or model",
            body = ErrorBody
        ),
        (
            status = CONFLICT,
            description = "The spending is limited, but the price of the model is not known",
            body = ErrorBody
        ),
    )
)]
async fn set_model(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Json(choice): Json<ModelChoice>,
) -> Result<axum::Json<Colleague>, ApiError> {
    let colleague = blocking(supervisor, move |supervisor| {
        supervisor.set_model(id, choice.model.as_deref())
    })
    .await?;
    Ok(axum::Json(describe(colleague)))
}

/// Delete a colleague
///
/// For good, with its conversation and what it wrote in the general channel.
/// Its missions are kept, but wait for another colleague. The files it created
/// are kept too. If it is busy, this answers after its current step.
#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "colleagues",
    operation_id = "delete_colleague",
    params(("id" = Uuid, Path, description = "Id of the colleague")),
    responses(
        (status = NO_CONTENT),
        (status = UNPROCESSABLE_ENTITY, description = "Unknown colleague", body = ErrorBody),
    )
)]
async fn delete(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| {
        supervisor.delete_colleague(id)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Mark a conversation as read
///
/// It remains so for all apps, even once restarted.
#[utoipa::path(
    post,
    path = "/{id}/read",
    tag = "colleagues",
    operation_id = "mark_conversation_read",
    params(("id" = Uuid, Path, description = "Id of the colleague")),
    request_body = ReadMark,
    responses(
        (status = OK, body = Colleague),
        (status = UNPROCESSABLE_ENTITY, description = "Unknown colleague", body = ErrorBody),
    )
)]
async fn mark_read(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Json(mark): Json<ReadMark>,
) -> Result<axum::Json<Colleague>, ApiError> {
    let until = system_time(mark.until);
    let colleague = blocking(supervisor, move |supervisor| {
        supervisor.mark_read(id, until)
    })
    .await?;
    Ok(axum::Json(describe(colleague)))
}
