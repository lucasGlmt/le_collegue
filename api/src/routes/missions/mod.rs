pub(super) mod schema;

use axum::extract::State;
use axum::http::StatusCode;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::error::ApiError;
use super::extract::{Json, Path, Query};
use super::{Shared, blocking};
use protocol::{
    Action, Assignment, ErrorBody, JournalPage, Mission, ModelChoice, NewMission, Note,
};
use schema::{Filter, Page};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(routes!(list, create))
        .routes(routes!(get))
        .routes(routes!(journal))
        .routes(routes!(notes))
        .routes(routes!(act))
        .routes(routes!(assign))
        .routes(routes!(set_model))
}

/// List missions
///
/// Oldest first, without the conversations: these are with colleagues. For instance, `?state=awaiting_approval` lists the agents
/// waiting for an approval.
#[utoipa::path(
    get,
    path = "/",
    tag = "missions",
    operation_id = "list_missions",
    params(Filter),
    responses(
        (status = OK, body = Vec<Mission>),
        (status = BAD_REQUEST, description = "Invalid filter", body = ErrorBody),
    )
)]
async fn list(
    State(supervisor): State<Shared>,
    Query(filter): Query<Filter>,
) -> Result<axum::Json<Vec<Mission>>, ApiError> {
    let missions = blocking(supervisor, |supervisor| supervisor.missions()).await?;
    let missions = missions
        .iter()
        .map(schema::mission)
        .filter(|mission| filter.accepts(mission))
        .collect();
    Ok(axum::Json(missions))
}

/// Create a mission
///
/// It is a draft: nothing happens until it is submitted, then activated.
#[utoipa::path(
    post,
    path = "/",
    tag = "missions",
    operation_id = "create_mission",
    request_body = NewMission,
    responses(
        (status = CREATED, body = Mission),
        (
            status = UNPROCESSABLE_ENTITY,
            description = "Invalid mission or unknown colleague",
            body = ErrorBody
        ),
    )
)]
async fn create(
    State(supervisor): State<Shared>,
    Json(new): Json<NewMission>,
) -> Result<(StatusCode, axum::Json<Mission>), ApiError> {
    let mission = blocking(supervisor, move |supervisor| {
        supervisor.create_mission(new.colleague_id, &new.objective, new.model.as_deref())
    })
    .await?;
    Ok((StatusCode::CREATED, axum::Json(schema::mission(&mission))))
}

/// Get a mission
#[utoipa::path(
    get,
    path = "/{id}",
    tag = "missions",
    operation_id = "get_mission",
    params(("id" = Uuid, Path, description = "Id of the mission")),
    responses(
        (status = OK, body = Mission),
        (status = NOT_FOUND, description = "Unknown mission", body = ErrorBody),
    )
)]
async fn get(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
) -> Result<axum::Json<Mission>, ApiError> {
    let mission = blocking(supervisor, move |supervisor| supervisor.mission(id)).await?;
    Ok(axum::Json(schema::mission(&mission)))
}

/// Read a journal
///
/// What happened during the mission, oldest first, by pages.
#[utoipa::path(
    get,
    path = "/{id}/journal",
    tag = "missions",
    operation_id = "get_journal",
    params(("id" = Uuid, Path, description = "Id of the mission"), Page),
    responses(
        (status = OK, body = JournalPage),
        (status = NOT_FOUND, description = "Unknown mission", body = ErrorBody),
    )
)]
async fn journal(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Query(page): Query<Page>,
) -> Result<axum::Json<JournalPage>, ApiError> {
    let (from, limit) = (page.from(), page.limit());
    let entries = blocking(supervisor, move |supervisor| {
        // One more, to know whether there is a next page.
        supervisor.journal(id, from, limit + 1)
    })
    .await?;
    Ok(axum::Json(schema::journal_page(entries, from, limit)))
}

/// List notes
///
/// What the agent keeps in mind during the whole mission, by title. Change them
/// with the actions `save_note` and `delete_note`.
#[utoipa::path(
    get,
    path = "/{id}/notes",
    tag = "missions",
    operation_id = "list_notes",
    params(("id" = Uuid, Path, description = "Id of the mission")),
    responses(
        (status = OK, body = Vec<Note>),
        (status = NOT_FOUND, description = "Unknown mission", body = ErrorBody),
    )
)]
async fn notes(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
) -> Result<axum::Json<Vec<Note>>, ApiError> {
    let memory = blocking(supervisor, move |supervisor| supervisor.notes(id)).await?;
    Ok(axum::Json(
        memory
            .iter()
            .map(|(title, note)| schema::note(title, note))
            .collect(),
    ))
}

/// Give a mission to a colleague
///
/// Or take it away, with `null`: the mission then waits for another one. Its
/// journal and notes are kept, but an approval being asked is cancelled. This
/// answers once done and saved: if the agent is busy, after its current step.
#[utoipa::path(
    put,
    path = "/{id}/colleague",
    tag = "missions",
    operation_id = "assign_mission",
    params(("id" = Uuid, Path, description = "Id of the mission")),
    request_body = Assignment,
    responses(
        (status = OK, description = "The updated mission", body = Mission),
        (status = NOT_FOUND, description = "Unknown mission", body = ErrorBody),
        (status = CONFLICT, description = "Conversation, or mission over", body = ErrorBody),
        (status = UNPROCESSABLE_ENTITY, description = "Unknown colleague", body = ErrorBody),
        (
            status = SERVICE_UNAVAILABLE,
            description = "The agent stopped because of an error",
            body = ErrorBody
        ),
    )
)]
async fn assign(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Json(assignment): Json<Assignment>,
) -> Result<axum::Json<Mission>, ApiError> {
    let mission = blocking(supervisor, move |supervisor| {
        supervisor.assign(id, assignment.colleague_id)
    })
    .await?;
    Ok(axum::Json(schema::mission(&mission)))
}

/// Choose the model of a mission or a conversation
///
/// Or, with `null`, rely again on the one of its colleague. This applies from its next
/// decision, without waking it up.
#[utoipa::path(
    put,
    path = "/{id}/model",
    tag = "missions",
    operation_id = "choose_mission_model",
    params(("id" = Uuid, Path, description = "Id of the mission")),
    request_body = ModelChoice,
    responses(
        (status = OK, description = "The updated mission", body = Mission),
        (status = NOT_FOUND, description = "Unknown mission", body = ErrorBody),
        (
            status = CONFLICT,
            description = "Mission over, or spending limited but price of the model not known",
            body = ErrorBody
        ),
        (status = UNPROCESSABLE_ENTITY, description = "Unknown model", body = ErrorBody),
    )
)]
async fn set_model(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Json(choice): Json<ModelChoice>,
) -> Result<axum::Json<Mission>, ApiError> {
    let mission = blocking(supervisor, move |supervisor| {
        supervisor.set_mission_model(id, choice.model.as_deref())
    })
    .await?;
    Ok(axum::Json(schema::mission(&mission)))
}

/// Act on a mission
///
/// Changes its status or replies to its agent. This answers once done and
/// saved: if the agent is busy, after its current step.
#[utoipa::path(
    post,
    path = "/{id}/actions",
    tag = "missions",
    operation_id = "act_on_mission",
    params(("id" = Uuid, Path, description = "Id of the mission")),
    request_body = Action,
    responses(
        (status = OK, description = "The updated mission", body = Mission),
        (status = NOT_FOUND, description = "Unknown mission or note", body = ErrorBody),
        (
            status = CONFLICT,
            description = "Not possible now, or no longer what the agent asks for",
            body = ErrorBody
        ),
        (status = UNPROCESSABLE_ENTITY, description = "Invalid action", body = ErrorBody),
        (
            status = SERVICE_UNAVAILABLE,
            description = "The agent stopped because of an error",
            body = ErrorBody
        ),
    )
)]
async fn act(
    State(supervisor): State<Shared>,
    Path(id): Path<Uuid>,
    Json(action): Json<Action>,
) -> Result<axum::Json<Mission>, ApiError> {
    // What lets agents work, unlike what stops them.
    let is_call = matches!(
        action,
        Action::Say { .. }
            | Action::Answer { .. }
            | Action::Approve { .. }
            | Action::Deny { .. }
            | Action::Activate
            | Action::Resume
    );
    let mission = blocking(supervisor, move |supervisor| {
        let mission = supervisor.act(id, schema::action(action))?;
        if is_call && supervisor.is_everyone_away() {
            supervisor.call_everyone_back();
            return supervisor.mission(id);
        }
        Ok(mission)
    })
    .await?;
    Ok(axum::Json(schema::mission(&mission)))
}
