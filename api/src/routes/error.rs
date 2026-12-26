use std::fmt::Display;

use axum::extract::rejection::{BytesRejection, JsonRejection, PathRejection, QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use protocol::ErrorBody;
use skills::manage::ChangeError;

use crate::SupervisorError;

/// An error, always answered as an [`ErrorBody`].
#[derive(Debug)]
pub(super) struct ApiError {
    status: StatusCode,
    body: ErrorBody,
}

impl ApiError {
    fn new(status: StatusCode, code: &'static str, message: impl Display) -> Self {
        Self {
            status,
            body: ErrorBody {
                code: code.into(),
                message: message.to_string(),
                text: None,
            },
        }
    }

    pub(super) fn not_found(message: &str) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", message)
    }

    pub(super) fn method_not_allowed() -> Self {
        Self::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "method_not_allowed",
            "this route does not support this method",
        )
    }

    pub(super) fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "the token is missing or wrong: send it as \"Authorization: Bearer <token>\"",
        )
    }

    /// Logs the error, but does not reveal it to the client.
    pub(super) fn internal(error: impl Display) -> Self {
        tracing::error!(%error, "internal error");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "internal error, see the logs of the server",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, axum::Json(self.body)).into_response()
    }
}

impl From<SupervisorError> for ApiError {
    fn from(error: SupervisorError) -> Self {
        use SupervisorError as E;
        use engine::{EngineError, MemoryError, MissionError};
        use store::StoreError;

        let (status, code) = match &error {
            E::UnknownMission(_) => (StatusCode::NOT_FOUND, "unknown_mission"),
            E::UnknownProject(_) => (StatusCode::NOT_FOUND, "unknown_project"),
            E::UnknownColleague(_) => (StatusCode::UNPROCESSABLE_ENTITY, "unknown_colleague"),
            E::Colleague(_) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid_colleague"),
            E::Mission(MissionError::BlankObjective) => {
                (StatusCode::UNPROCESSABLE_ENTITY, "invalid_mission")
            }
            E::Mission(MissionError::InvalidTransition { .. } | MissionError::Endless { .. }) => {
                (StatusCode::CONFLICT, "invalid_transition")
            }
            E::Engine(EngineError::InvalidMessage) => {
                (StatusCode::UNPROCESSABLE_ENTITY, "invalid_message")
            }
            E::Engine(EngineError::MissionOver(_)) => (StatusCode::CONFLICT, "mission_over"),
            E::Engine(_) => (StatusCode::CONFLICT, "nothing_pending"),
            E::Memory(MemoryError::Unknown(_)) => (StatusCode::NOT_FOUND, "unknown_note"),
            E::Memory(MemoryError::Full) => (StatusCode::CONFLICT, "memory_full"),
            E::Memory(MemoryError::Protected(_)) => (StatusCode::CONFLICT, "protected_note"),
            E::Memory(
                MemoryError::Blank | MemoryError::TitleTooLong | MemoryError::TextTooLong,
            ) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid_note"),
            E::Change(ChangeError::Taken) => (StatusCode::CONFLICT, "file_exists"),
            E::Change(ChangeError::Reserved) => (StatusCode::CONFLICT, "file_reserved"),
            E::Change(ChangeError::Unknown) => (StatusCode::NOT_FOUND, "unknown_file"),
            E::Change(ChangeError::TooBig) => (StatusCode::PAYLOAD_TOO_LARGE, "file_too_big"),
            E::Change(ChangeError::Invalid(_)) => {
                (StatusCode::UNPROCESSABLE_ENTITY, "invalid_file")
            }
            E::Store(StoreError::NameTaken) => (StatusCode::CONFLICT, "name_taken"),
            E::Store(StoreError::Project(_)) => {
                (StatusCode::UNPROCESSABLE_ENTITY, "invalid_project")
            }
            E::UnknownFile(_) => (StatusCode::NOT_FOUND, "unknown_file"),
            E::UnknownFolder(_) => (StatusCode::NOT_FOUND, "unknown_folder"),
            E::InvalidSite(_) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid_site"),
            E::UnknownPlugin(_) => (StatusCode::NOT_FOUND, "unknown_plugin"),
            E::InvalidSettings(_) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid_settings"),
            E::InvalidAccount(_) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid_account"),
            E::Plugin(_) => (StatusCode::BAD_GATEWAY, "plugin_failed"),
            E::OutdatedRequest(_) => (StatusCode::CONFLICT, "outdated_request"),
            E::UnknownModel(_) => (StatusCode::UNPROCESSABLE_ENTITY, "unknown_model"),
            E::InvalidBlockedCommands => {
                (StatusCode::UNPROCESSABLE_ENTITY, "invalid_blocked_commands")
            }
            E::UnknownCommand => (StatusCode::NOT_FOUND, "unknown_command"),
            E::InvalidBudget => (StatusCode::UNPROCESSABLE_ENTITY, "invalid_budget"),
            E::InvalidIdleDays => (StatusCode::UNPROCESSABLE_ENTITY, "invalid_idle_days"),
            E::InvalidLeave => (StatusCode::UNPROCESSABLE_ENTITY, "invalid_leave"),
            E::UnknownPrice => (StatusCode::CONFLICT, "unknown_price"),
            E::MissionOver(_) => (StatusCode::CONFLICT, "mission_over"),
            E::AgentStopped => (StatusCode::SERVICE_UNAVAILABLE, "agent_stopped"),
            E::Store(_) | E::Factory(_) | E::Folder(_) => return Self::internal(error),
        };
        let mut answer = Self::new(status, code, &error);
        if let E::Plugin(problem) = error {
            answer.body.text = Some(problem.0);
        }
        answer
    }
}

impl From<BytesRejection> for ApiError {
    fn from(rejection: BytesRejection) -> Self {
        match rejection.status() {
            StatusCode::PAYLOAD_TOO_LARGE => SupervisorError::from(ChangeError::TooBig).into(),
            status => Self::new(status, "invalid_body", rejection.body_text()),
        }
    }
}

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        Self::new(rejection.status(), "invalid_body", rejection.body_text())
    }
}

impl From<PathRejection> for ApiError {
    fn from(rejection: PathRejection) -> Self {
        Self::new(rejection.status(), "invalid_path", rejection.body_text())
    }
}

impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        Self::new(rejection.status(), "invalid_query", rejection.body_text())
    }
}
