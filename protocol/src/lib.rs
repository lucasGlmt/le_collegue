//! What is exchanged with the API, shared by the server and its clients so that
//! they can't disagree.
//!
//! These types are kept apart from those of the engine, which can so change
//! without breaking clients.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
#[cfg(feature = "openapi")]
use utoipa::ToSchema;
use uuid::Uuid;

/// An agent, to which missions are given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Colleague {
    pub id: Uuid,
    #[cfg_attr(feature = "openapi", schema(example = "Ada"))]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct NewColleague {
    /// Can't be blank.
    #[cfg_attr(feature = "openapi", schema(example = "Ada"))]
    pub name: String,
}

/// An objective given to a colleague.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Mission {
    pub id: Uuid,
    pub colleague_id: Uuid,
    #[cfg_attr(
        feature = "openapi",
        schema(example = "Remind me to take a break every hour")
    )]
    pub objective: String,
    pub status: MissionStatus,
    pub state: State,
    /// Whether an agent is in charge of the mission. False once it is over, or
    /// if the agent stopped because of an error.
    pub running: bool,
    /// Number of entries in its journal.
    pub journal_len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum MissionStatus {
    Draft,
    Pending,
    Active,
    Paused,
    Completed,
    Cancelled,
}

/// What the agent is doing, or waiting for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum State {
    /// About to act, or acting.
    Ready,
    /// Nothing to do for now.
    Sleeping {
        #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
        until: Timestamp,
    },
    /// Reply with the action `approve` or `deny`.
    AwaitingApproval {
        /// To be repeated in the reply.
        request: usize,
        skill: String,
        input: String,
    },
    /// Reply with the action `answer`.
    AwaitingAnswer {
        /// To be repeated in the reply.
        request: usize,
        question: String,
    },
    /// The mission is not active, see its status.
    Inactive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct NewMission {
    pub colleague_id: Uuid,
    /// Can't be blank.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "Remind me to take a break every hour")
    )]
    pub objective: String,
}

/// What to do on a mission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Mark a draft as ready.
    Submit,
    /// Start a pending mission.
    Activate,
    /// Suspend an active mission.
    Pause,
    /// Restart a paused mission.
    Resume,
    /// Abandon a mission for good.
    Cancel,
    /// Run the skill that the agent asks for.
    Approve {
        /// `request` of the state being replied to.
        request: usize,
    },
    /// Refuse to run the skill that the agent asks for.
    Deny {
        /// `request` of the state being replied to.
        request: usize,
        /// Explanation given to the agent.
        reason: String,
    },
    /// Answer the question of the agent.
    Answer {
        /// `request` of the state being replied to.
        request: usize,
        answer: String,
    },
    /// Write an instruction that the agent always keeps in mind and can't
    /// change. It replaces the note with the same title, even if the agent wrote
    /// it. This does not wake up the agent. There are at most 20 notes.
    SaveNote {
        /// At most 80 characters.
        title: String,
        /// At most 1000 characters.
        text: String,
    },
    /// Delete a note, whoever wrote it.
    DeleteNote { title: String },
}

/// Something that the agent keeps in mind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Note {
    /// Identifies it within the mission.
    pub title: String,
    pub text: String,
    pub author: Author,
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Author {
    /// A reminder of the agent to itself.
    Agent,
    /// An instruction of a human.
    Human,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct JournalPage {
    pub entries: Vec<Entry>,
    /// `from` of the next page. Null if this is the last one.
    pub next: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Entry {
    pub position: usize,
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub at: Timestamp,
    pub event: Event,
}

/// Something that happened during a mission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    SkillSucceeded {
        skill: String,
        input: String,
        output: String,
    },
    SkillFailed {
        skill: String,
        input: String,
        error: String,
    },
    ApprovalRequested {
        skill: String,
        input: String,
    },
    ApprovalGranted {
        skill: String,
        input: String,
    },
    ApprovalDenied {
        skill: String,
        input: String,
        reason: String,
    },
    HumanAsked {
        question: String,
    },
    HumanAnswered {
        question: String,
        answer: String,
    },
    /// The agent wrote a note.
    NoteSaved {
        title: String,
        text: String,
    },
    /// The agent deleted a note.
    NoteDeleted {
        title: String,
    },
    /// The agent was not allowed to change a note.
    NoteRejected {
        title: String,
        error: String,
    },
    /// The LLM failed to decide. The agent retries later.
    BrainFailed {
        error: String,
    },
    /// The agent acted too much in a row, and was put to sleep.
    StepLimitReached,
    Slept {
        #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
        until: Timestamp,
    },
    Completed {
        summary: String,
    },
}

/// Body of all errors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ErrorBody {
    /// Stable identifier, to be used by programs.
    #[cfg_attr(feature = "openapi", schema(example = "unknown_mission"))]
    pub code: String,
    /// Explanation for humans. It may change.
    pub message: String,
}
