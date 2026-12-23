//! Missions and their lifecycle.
//!
//! ```text
//! Draft --submit--> Pending --activate--> Active --complete--> Completed
//!                                         |    ^
//!                                       pause resume
//!                                         v    |
//!                                         Paused
//! ```
//!
//! [`Mission::cancel`] leads to `Cancelled` from any status that is not
//! [terminal](MissionStatus::is_terminal).
//!
//! A [conversation](Mission::conversation) starts `Active` and never ends: it can
//! only be paused and resumed.

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// Errors returned when creating a [`Mission`] or changing its status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum MissionError {
    /// The objective is empty or only contains whitespace.
    #[error("a mission's objective can't be blank")]
    BlankObjective,

    /// The action is not allowed in the mission's current status.
    #[error("can't {action} a mission that is {status}")]
    InvalidTransition {
        /// Name of the refused action, e.g. `"activate"`.
        action: &'static str,
        /// Status of the mission, left unchanged.
        status: MissionStatus,
    },

    /// A conversation never ends.
    #[error("can't {action} a conversation")]
    Endless {
        /// Name of the refused action.
        action: &'static str,
    },
}

/// Where a [`Mission`] stands in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissionStatus {
    /// Being written, not ready to start.
    Draft,
    /// Ready, waiting to be activated.
    Pending,
    /// In progress.
    Active,
    /// Suspended, can be resumed.
    Paused,
    /// Finished successfully. Terminal.
    Completed,
    /// Abandoned. Terminal.
    Cancelled,
}

impl MissionStatus {
    /// Whether the status is final, meaning no action can change it anymore.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled)
    }
}

impl fmt::Display for MissionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Draft => "draft",
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
        })
    }
}

/// An objective given to a [`Colleague`](crate::Colleague).
///
/// The status only changes through the methods below. A refused action returns
/// [`MissionError::InvalidTransition`] and leaves the mission unchanged.
///
/// ```
/// use engine::{Colleague, Mission};
///
/// let ada = Colleague::new("Ada").unwrap();
/// let mut mission = Mission::new(ada.id(), "Sort the inbox").unwrap();
///
/// let error = mission.activate().unwrap_err();
/// assert_eq!(error.to_string(), "can't activate a mission that is draft");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "MissionData")]
pub struct Mission {
    id: Uuid,
    colleague_id: Option<Uuid>,
    objective: String,
    status: MissionStatus,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    is_conversation: bool,
}

/// A deserialized [`Mission`] that is not validated yet.
#[derive(Deserialize)]
struct MissionData {
    id: Uuid,
    colleague_id: Option<Uuid>,
    objective: String,
    status: MissionStatus,
    #[serde(default)]
    is_conversation: bool,
}

impl TryFrom<MissionData> for Mission {
    type Error = MissionError;

    fn try_from(data: MissionData) -> Result<Self, MissionError> {
        let mission = Self::new(Uuid::nil(), data.objective)?;
        Ok(Self {
            id: data.id,
            colleague_id: data.colleague_id,
            status: data.status,
            is_conversation: data.is_conversation,
            ..mission
        })
    }
}

impl Mission {
    /// Creates a [`Draft`](MissionStatus::Draft) mission with a random id. The
    /// objective is kept as given.
    ///
    /// `colleague_id` is not checked: the caller must ensure it exists.
    ///
    /// # Errors
    ///
    /// Returns [`MissionError::BlankObjective`] if `objective` is empty or only
    /// contains whitespace.
    pub fn new(colleague_id: Uuid, objective: impl Into<String>) -> Result<Self, MissionError> {
        let objective = objective.into();
        if objective.trim().is_empty() {
            return Err(MissionError::BlankObjective);
        }

        Ok(Self {
            id: Uuid::new_v4(),
            colleague_id: Some(colleague_id),
            objective,
            status: MissionStatus::Draft,
            is_conversation: false,
        })
    }

    /// Creates an [`Active`](MissionStatus::Active) mission that never ends,
    /// where the human says over time what they need. The objective is how to
    /// behave in general.
    ///
    /// # Errors
    ///
    /// Same as [`new`](Self::new).
    pub fn conversation(
        colleague_id: Uuid,
        objective: impl Into<String>,
    ) -> Result<Self, MissionError> {
        Ok(Self {
            status: MissionStatus::Active,
            is_conversation: true,
            ..Self::new(colleague_id, objective)?
        })
    }

    /// Marks a draft as ready to start: `Draft` to `Pending`.
    ///
    /// # Errors
    ///
    /// Returns [`MissionError::InvalidTransition`] from any other status.
    pub fn submit(&mut self) -> Result<(), MissionError> {
        self.transition(
            "submit",
            self.status == MissionStatus::Draft,
            MissionStatus::Pending,
        )
    }

    /// Starts a pending mission: `Pending` to `Active`.
    ///
    /// # Errors
    ///
    /// Returns [`MissionError::InvalidTransition`] from any other status. A
    /// paused mission restarts with [`resume`](Self::resume).
    pub fn activate(&mut self) -> Result<(), MissionError> {
        self.transition(
            "activate",
            self.status == MissionStatus::Pending,
            MissionStatus::Active,
        )
    }

    /// Suspends an active mission: `Active` to `Paused`.
    ///
    /// # Errors
    ///
    /// Returns [`MissionError::InvalidTransition`] from any other status.
    pub fn pause(&mut self) -> Result<(), MissionError> {
        self.transition(
            "pause",
            self.status == MissionStatus::Active,
            MissionStatus::Paused,
        )
    }

    /// Restarts a paused mission: `Paused` to `Active`.
    ///
    /// # Errors
    ///
    /// Returns [`MissionError::InvalidTransition`] from any other status.
    pub fn resume(&mut self) -> Result<(), MissionError> {
        self.transition(
            "resume",
            self.status == MissionStatus::Paused,
            MissionStatus::Active,
        )
    }

    /// Gives the mission to a colleague, or to nobody. Its status is kept, but
    /// nothing happens without a colleague.
    ///
    /// `colleague_id` is not checked: the caller must ensure it exists.
    ///
    /// # Errors
    ///
    /// Returns [`MissionError::InvalidTransition`] if the mission is already
    /// completed or cancelled, or [`MissionError::Endless`] for a conversation.
    pub fn assign(&mut self, colleague_id: Option<Uuid>) -> Result<(), MissionError> {
        if self.is_conversation {
            return Err(MissionError::Endless { action: "reassign" });
        }
        self.transition("reassign", !self.status.is_terminal(), self.status)?;
        self.colleague_id = colleague_id;
        Ok(())
    }

    /// Replaces the objective. The status is kept.
    ///
    /// # Errors
    ///
    /// Returns [`MissionError::BlankObjective`],
    /// [`MissionError::InvalidTransition`] if the mission is already completed or
    /// cancelled, or [`MissionError::Endless`] for a conversation.
    pub fn redefine(&mut self, objective: impl Into<String>) -> Result<(), MissionError> {
        if self.is_conversation {
            return Err(MissionError::Endless { action: "redefine" });
        }
        let objective = objective.into();
        if objective.trim().is_empty() {
            return Err(MissionError::BlankObjective);
        }
        self.transition("redefine", !self.status.is_terminal(), self.status)?;
        self.objective = objective;
        Ok(())
    }

    /// Finishes an active mission: `Active` to `Completed`.
    ///
    /// # Errors
    ///
    /// Returns [`MissionError::InvalidTransition`] from any other status, or
    /// [`MissionError::Endless`] for a conversation.
    pub fn complete(&mut self) -> Result<(), MissionError> {
        if self.is_conversation {
            return Err(MissionError::Endless { action: "complete" });
        }
        self.transition(
            "complete",
            self.status == MissionStatus::Active,
            MissionStatus::Completed,
        )
    }

    /// Abandons a mission that is not over yet, leading to `Cancelled`.
    ///
    /// # Errors
    ///
    /// Returns [`MissionError::InvalidTransition`] if the mission is already
    /// completed or cancelled, or [`MissionError::Endless`] for a conversation.
    pub fn cancel(&mut self) -> Result<(), MissionError> {
        if self.is_conversation {
            return Err(MissionError::Endless { action: "cancel" });
        }
        self.transition(
            "cancel",
            !self.status.is_terminal(),
            MissionStatus::Cancelled,
        )
    }

    /// Whether it is a [conversation](Self::conversation).
    pub fn is_conversation(&self) -> bool {
        self.is_conversation
    }

    /// The mission's unique id.
    pub fn id(&self) -> Uuid {
        self.id
    }

    /// Id of the colleague in charge of the mission, if any. A conversation always
    /// has one.
    pub fn colleague_id(&self) -> Option<Uuid> {
        self.colleague_id
    }

    /// What the colleague has to achieve.
    pub fn objective(&self) -> &str {
        &self.objective
    }

    /// The mission's current status.
    pub fn status(&self) -> MissionStatus {
        self.status
    }

    fn transition(
        &mut self,
        action: &'static str,
        allowed: bool,
        to: MissionStatus,
    ) -> Result<(), MissionError> {
        if !allowed {
            return Err(MissionError::InvalidTransition {
                action,
                status: self.status,
            });
        }

        self.status = to;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::MissionStatus::*;
    use super::*;

    const ALL: [MissionStatus; 6] = [Draft, Pending, Active, Paused, Completed, Cancelled];

    fn mission(status: MissionStatus) -> Mission {
        let mut mission = Mission::new(Uuid::new_v4(), "Sort the inbox").unwrap();
        mission.status = status;
        mission
    }

    /// Runs an action from every status: it must lead to `to` from the
    /// `allowed` ones, and fail without changing anything from the others.
    #[track_caller]
    fn check(
        name: &'static str,
        action: fn(&mut Mission) -> Result<(), MissionError>,
        allowed: &[MissionStatus],
        to: MissionStatus,
    ) {
        for from in ALL {
            let mut mission = mission(from);
            let result = action(&mut mission);

            if allowed.contains(&from) {
                assert_eq!(result, Ok(()), "{name} from {from}");
                assert_eq!(mission.status(), to, "{name} from {from}");
            } else {
                let error = MissionError::InvalidTransition {
                    action: name,
                    status: from,
                };
                assert_eq!(result, Err(error), "{name} from {from}");
                assert_eq!(mission.status(), from, "{name} from {from}");
            }
        }
    }

    #[test]
    fn new_mission_is_a_draft() {
        let colleague_id = Uuid::new_v4();
        let mission = Mission::new(colleague_id, "Sort the inbox").unwrap();

        assert_eq!(mission.colleague_id(), Some(colleague_id));
        assert_eq!(mission.objective(), "Sort the inbox");
        assert_eq!(mission.status(), Draft);
    }

    #[test]
    fn missions_have_distinct_ids() {
        assert_ne!(mission(Draft).id(), mission(Draft).id());
    }

    #[test]
    fn blank_objectives_are_rejected() {
        for objective in ["", "   ", "\t\n"] {
            assert_eq!(
                Mission::new(Uuid::new_v4(), objective).unwrap_err(),
                MissionError::BlankObjective,
                "{objective:?}"
            );
        }
    }

    #[test]
    fn submit_transitions() {
        check("submit", Mission::submit, &[Draft], Pending);
    }

    #[test]
    fn activate_transitions() {
        check("activate", Mission::activate, &[Pending], Active);
    }

    #[test]
    fn pause_transitions() {
        check("pause", Mission::pause, &[Active], Paused);
    }

    #[test]
    fn resume_transitions() {
        check("resume", Mission::resume, &[Paused], Active);
    }

    #[test]
    fn complete_transitions() {
        check("complete", Mission::complete, &[Active], Completed);
    }

    #[test]
    fn cancel_transitions() {
        let allowed = [Draft, Pending, Active, Paused];
        check("cancel", Mission::cancel, &allowed, Cancelled);
    }

    #[test]
    fn objective_changes_until_the_mission_is_over() {
        for status in ALL {
            let mut mission = mission(status);
            assert_eq!(mission.redefine(" "), Err(MissionError::BlankObjective));
            let result = mission.redefine("Sort the photos");
            assert_eq!(result.is_ok(), !status.is_terminal(), "{status}");
            let expected = match status.is_terminal() {
                true => "Sort the inbox",
                false => "Sort the photos",
            };
            assert_eq!(mission.objective(), expected, "{status}");
            assert_eq!(mission.status(), status);
        }
    }

    #[test]
    fn only_completed_and_cancelled_are_terminal() {
        let terminal: Vec<_> = ALL.into_iter().filter(|s| s.is_terminal()).collect();
        assert_eq!(terminal, [Completed, Cancelled]);
    }
}
