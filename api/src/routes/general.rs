use axum::extract::State;
use axum::http::StatusCode;
use protocol::{Delivery, ErrorBody, GeneralChannel, GeneralMessage, NewMessage, ReadMark};
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::{Json, Query};
use super::{Shared, blocking, system_time, timestamp};
use crate::{Supervisor, SupervisorError};

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(routes!(get))
        .routes(routes!(mark_read))
        .routes(routes!(list, send))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct Last {
    /// Maximum number of messages: 50 by default, 200 at most.
    limit: Option<usize>,
}

fn describe(message: store::GeneralMessage) -> GeneralMessage {
    GeneralMessage {
        at: timestamp(message.at),
        author: message.author,
        text: message.text,
    }
}

fn channel(supervisor: &Supervisor) -> Result<GeneralChannel, SupervisorError> {
    Ok(GeneralChannel {
        unread: supervisor.general_unread()?,
        away: supervisor.is_everyone_away(),
        budget: supervisor.budget_alert()?,
    })
}

/// Get the general channel
#[utoipa::path(
    get,
    path = "/",
    tag = "general",
    operation_id = "get_general",
    responses((status = OK, body = GeneralChannel))
)]
async fn get(State(supervisor): State<Shared>) -> Result<axum::Json<GeneralChannel>, ApiError> {
    let channel = blocking(supervisor, channel).await?;
    Ok(axum::Json(channel))
}

/// Mark the general channel as read
///
/// It remains so for all apps, even once restarted.
#[utoipa::path(
    post,
    path = "/read",
    tag = "general",
    operation_id = "mark_general_read",
    request_body = ReadMark,
    responses((status = OK, body = GeneralChannel))
)]
async fn mark_read(
    State(supervisor): State<Shared>,
    Json(mark): Json<ReadMark>,
) -> Result<axum::Json<GeneralChannel>, ApiError> {
    let until = system_time(mark.until);
    let channel = blocking(supervisor, move |supervisor| {
        supervisor.mark_general_read(until)?;
        channel(supervisor)
    })
    .await?;
    Ok(axum::Json(channel))
}

/// Read the general channel
///
/// The latest messages, oldest first.
#[utoipa::path(
    get,
    path = "/messages",
    tag = "general",
    operation_id = "list_general_messages",
    params(Last),
    responses(
        (status = OK, body = Vec<GeneralMessage>),
        (status = BAD_REQUEST, description = "Invalid limit", body = ErrorBody),
    )
)]
async fn list(
    State(supervisor): State<Shared>,
    Query(last): Query<Last>,
) -> Result<axum::Json<Vec<GeneralMessage>>, ApiError> {
    let limit = last.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let messages = blocking(supervisor, move |supervisor| supervisor.general(limit)).await?;
    Ok(axum::Json(messages.into_iter().map(describe).collect()))
}

/// Write to all colleagues
///
/// Or only to those named in the message, such as `@Ada`. They may reply here
/// later. This answers once they all got it: if one is busy, after its current
/// step.
#[utoipa::path(
    post,
    path = "/messages",
    tag = "general",
    operation_id = "send_general_message",
    request_body = NewMessage,
    responses(
        (status = CREATED, body = Delivery),
        (status = UNPROCESSABLE_ENTITY, description = "Invalid message", body = ErrorBody),
    )
)]
async fn send(
    State(supervisor): State<Shared>,
    Json(new): Json<NewMessage>,
) -> Result<(StatusCode, axum::Json<Delivery>), ApiError> {
    let (message, recipients) =
        blocking(supervisor, move |supervisor| supervisor.announce(&new.text)).await?;
    let delivery = Delivery {
        message: describe(message),
        recipients,
    };
    Ok((StatusCode::CREATED, axum::Json(delivery)))
}
