//! What is sent and received, kept apart from the types of the engine so that
//! these can change without breaking clients.

use std::time::SystemTime;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::MissionView;

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;

/// An objective given to a colleague.
#[derive(Serialize, ToSchema)]
pub(super) struct Mission {
    id: Uuid,
    colleague_id: Uuid,
    #[schema(example = "Remind me to take a break every hour")]
    objective: String,
    status: MissionStatus,
    state: State,
    /// Whether an agent is in charge of the mission. False once it is over, or
    /// if the agent stopped because of an error.
    running: bool,
    /// Number of entries in its journal.
    journal_len: usize,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum MissionStatus {
    Draft,
    Pending,
    Active,
    Paused,
    Completed,
    Cancelled,
}

/// What the agent is doing, or waiting for.
#[derive(Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
enum State {
    /// About to act, or acting.
    Ready,
    /// Nothing to do for now.
    Sleeping {
        #[schema(value_type = String, format = DateTime)]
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

impl From<&MissionView> for Mission {
    fn from(view: &MissionView) -> Self {
        let mission = &view.overview.mission;
        let request = view.pending_request().unwrap_or_default();

        Self {
            id: mission.id(),
            colleague_id: mission.colleague_id(),
            objective: mission.objective().into(),
            status: mission.status().into(),
            state: match view.overview.state.clone() {
                engine::State::Ready => State::Ready,
                engine::State::Sleeping { until } => State::Sleeping {
                    until: timestamp(until),
                },
                engine::State::AwaitingApproval { skill, input } => State::AwaitingApproval {
                    request,
                    skill,
                    input,
                },
                engine::State::AwaitingAnswer { question } => {
                    State::AwaitingAnswer { request, question }
                }
                engine::State::Inactive(_) => State::Inactive,
            },
            running: view.running,
            journal_len: view.overview.journal_len,
        }
    }
}

impl From<engine::MissionStatus> for MissionStatus {
    fn from(status: engine::MissionStatus) -> Self {
        match status {
            engine::MissionStatus::Draft => Self::Draft,
            engine::MissionStatus::Pending => Self::Pending,
            engine::MissionStatus::Active => Self::Active,
            engine::MissionStatus::Paused => Self::Paused,
            engine::MissionStatus::Completed => Self::Completed,
            engine::MissionStatus::Cancelled => Self::Cancelled,
        }
    }
}

#[derive(Deserialize, ToSchema)]
pub(super) struct NewMission {
    pub(super) colleague_id: Uuid,
    /// Can't be blank.
    #[schema(example = "Remind me to take a break every hour")]
    pub(super) objective: String,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct Filter {
    /// Only missions with this status.
    status: Option<MissionStatus>,
    /// Only missions whose agent is in this state.
    #[param(inline)]
    state: Option<StateKind>,
}

/// The types of [`State`].
#[derive(Clone, Copy, PartialEq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum StateKind {
    Ready,
    Sleeping,
    AwaitingApproval,
    AwaitingAnswer,
    Inactive,
}

impl Filter {
    pub(super) fn accepts(&self, mission: &Mission) -> bool {
        let kind = match mission.state {
            State::Ready => StateKind::Ready,
            State::Sleeping { .. } => StateKind::Sleeping,
            State::AwaitingApproval { .. } => StateKind::AwaitingApproval,
            State::AwaitingAnswer { .. } => StateKind::AwaitingAnswer,
            State::Inactive => StateKind::Inactive,
        };
        self.status.is_none_or(|status| status == mission.status)
            && self.state.is_none_or(|state| state == kind)
    }
}

/// What to do on a mission.
#[derive(Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum Action {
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

impl From<Action> for crate::Action {
    fn from(action: Action) -> Self {
        match action {
            Action::Submit => Self::Submit,
            Action::Activate => Self::Activate,
            Action::Pause => Self::Pause,
            Action::Resume => Self::Resume,
            Action::Cancel => Self::Cancel,
            Action::Approve { request } => Self::Approve { request },
            Action::Deny { request, reason } => Self::Deny { request, reason },
            Action::Answer { request, answer } => Self::Answer { request, answer },
            Action::SaveNote { title, text } => Self::SaveNote { title, text },
            Action::DeleteNote { title } => Self::DeleteNote { title },
        }
    }
}

/// Something that the agent keeps in mind.
#[derive(Serialize, ToSchema)]
pub(super) struct Note {
    /// Identifies it within the mission.
    title: String,
    text: String,
    author: Author,
    #[schema(value_type = String, format = DateTime)]
    updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum Author {
    /// A reminder of the agent to itself.
    Agent,
    /// An instruction of a human.
    Human,
}

impl From<(&str, &engine::Note)> for Note {
    fn from((title, note): (&str, &engine::Note)) -> Self {
        Self {
            title: title.into(),
            text: note.text.clone(),
            author: match note.author {
                engine::Author::Agent => Author::Agent,
                engine::Author::Human => Author::Human,
            },
            updated_at: timestamp(note.updated_at),
        }
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct Page {
    /// Position of the first entry, 0 being the oldest.
    #[serde(default)]
    pub(super) from: usize,
    /// Maximum number of entries: 50 by default, 200 at most.
    limit: Option<usize>,
}

impl Page {
    pub(super) fn limit(&self) -> usize {
        self.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
    }
}

#[derive(Serialize, ToSchema)]
pub(super) struct JournalPage {
    entries: Vec<Entry>,
    /// `from` of the next page. Null if this is the last one.
    next: Option<usize>,
}

impl JournalPage {
    /// Expects one more entry than `limit` if there is a next page.
    pub(super) fn new(mut entries: Vec<engine::Entry>, from: usize, limit: usize) -> Self {
        let next = (entries.len() > limit).then_some(from + limit);
        entries.truncate(limit);

        Self {
            entries: entries
                .into_iter()
                .zip(from..)
                .map(|(entry, position)| Entry {
                    position,
                    at: timestamp(entry.at),
                    event: entry.event.into(),
                })
                .collect(),
            next,
        }
    }
}

#[derive(Serialize, ToSchema)]
struct Entry {
    position: usize,
    #[schema(value_type = String, format = DateTime)]
    at: Timestamp,
    event: Event,
}

/// Something that happened during a mission.
#[derive(Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event {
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
        #[schema(value_type = String, format = DateTime)]
        until: Timestamp,
    },
    Completed {
        summary: String,
    },
}

impl From<engine::Event> for Event {
    fn from(event: engine::Event) -> Self {
        use engine::Event as E;

        match event {
            E::SkillSucceeded {
                skill,
                input,
                output,
            } => Self::SkillSucceeded {
                skill,
                input,
                output,
            },
            E::SkillFailed {
                skill,
                input,
                error,
            } => Self::SkillFailed {
                skill,
                input,
                error,
            },
            E::ApprovalRequested { skill, input } => Self::ApprovalRequested { skill, input },
            E::ApprovalGranted { skill, input } => Self::ApprovalGranted { skill, input },
            E::ApprovalDenied {
                skill,
                input,
                reason,
            } => Self::ApprovalDenied {
                skill,
                input,
                reason,
            },
            E::HumanAsked { question } => Self::HumanAsked { question },
            E::HumanAnswered { question, answer } => Self::HumanAnswered { question, answer },
            E::NoteSaved { title, text } => Self::NoteSaved { title, text },
            E::NoteDeleted { title } => Self::NoteDeleted { title },
            E::NoteRejected { title, error } => Self::NoteRejected { title, error },
            E::BrainFailed { error } => Self::BrainFailed { error },
            E::StepLimitReached => Self::StepLimitReached,
            E::Slept { until } => Self::Slept {
                until: timestamp(until),
            },
            E::Completed { summary } => Self::Completed { summary },
        }
    }
}

/// The store only accepts times that fit.
fn timestamp(time: SystemTime) -> Timestamp {
    Timestamp::try_from(time).unwrap_or(Timestamp::MAX)
}
