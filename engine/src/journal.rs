//! What happened during a mission.

use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::review::Finding;
use crate::{Project, Promise, PromiseChange, Sprint};

/// A dated [`Event`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// When it happened, as given to the engine by its caller.
    pub at: SystemTime,
    /// What happened.
    pub event: Event,
}

/// Where a message is written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// Between the human and this agent.
    #[default]
    Private,
    /// Shared by the human and all agents.
    General,
}

/// What a mission tells the human, through the conversation of its colleague.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)] // Fields are self-explanatory.
pub enum Report {
    /// It wrote a message.
    Said { text: String },
    /// It waits for an answer.
    Asked { question: String },
    /// It waits for an approval, which can't be given by a message.
    NeedsApproval { skill: String },
    /// It is over.
    Completed { summary: String },
    /// Its colleague spent too much, and does nothing until then.
    OutOfBudget { until: SystemTime },
    /// Its sprint started, progressed or ended. This is how it is now.
    Sprint { sprint: Sprint },
}

/// Something that happened during a mission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)] // Fields are self-explanatory.
pub enum Event {
    /// A skill ran successfully.
    SkillSucceeded {
        skill: String,
        input: String,
        output: String,
    },
    /// A skill failed, or does not exist.
    SkillFailed {
        skill: String,
        input: String,
        error: String,
    },
    /// A sensitive skill is waiting for a human's approval.
    ApprovalRequested { skill: String, input: String },
    /// A human approved the requested run. Its result is the next entry.
    ApprovalGranted { skill: String, input: String },
    /// A human refused the requested run.
    ApprovalDenied {
        skill: String,
        input: String,
        reason: String,
    },
    /// The agent asked a question.
    HumanAsked { question: String },
    /// A human answered the question.
    HumanAnswered { question: String, answer: String },
    /// A human wrote to the agent.
    HumanSaid {
        text: String,
        #[serde(default)]
        channel: Channel,
    },
    /// The human asked something about this mission in the conversation with its
    /// colleague, who passed it on.
    Requested { text: String },
    /// In a conversation: a mission of the colleague told the human something.
    MissionReported {
        mission: Uuid,
        objective: String,
        report: Report,
    },
    /// The agent wrote to the human.
    AgentSaid {
        text: String,
        #[serde(default)]
        channel: Channel,
    },
    /// The agent wrote a note. Those of humans are not logged.
    NoteSaved { title: String, text: String },
    /// The agent deleted a note.
    NoteDeleted { title: String },
    /// The agent was not allowed to change a note.
    NoteRejected { title: String, error: String },
    /// A sprint started, progressed or ended. This is how it is now.
    SprintChanged { sprint: Sprint },
    /// The agent promised something to the human, or ended a promise.
    PromiseChanged {
        title: String,
        change: PromiseChange,
        /// All those that are left to keep, the oldest first.
        open: Vec<Promise>,
    },
    /// The agent looks by itself at what could help the human. It can only read, and
    /// write a single message.
    RoundStarted,
    /// The agent works on this project from now on.
    ProjectOpened { project: Project },
    /// The agent explained something to those who work on its project.
    ProjectNoted { text: String },
    /// The agent asked for a review of these files. The reviewer works until it is
    /// done, then the agent goes on.
    ReviewStarted { files: Vec<String> },
    /// The reviewer read something by itself. The output tells why if it failed.
    ReviewerRead {
        skill: String,
        input: String,
        output: String,
    },
    /// The reviewer told what it compared, and the problems it found.
    Reviewed {
        checks: Vec<String>,
        findings: Vec<Finding>,
    },
    /// The review could not start or be finished.
    ReviewStopped { reason: String },
    /// The brain failed to decide.
    BrainFailed { error: String },
    /// The agent used all its steps for this wake-up.
    StepLimitReached,
    /// The colleague spent all it could: the agent does nothing until then, or
    /// until the limit changes.
    OutOfBudget { until: SystemTime },
    /// The agent went to sleep.
    Slept { until: SystemTime },
    /// The agent has nothing to do until a human writes.
    Idled,
    /// The agent chose what wakes it up, instead of what it followed before.
    Followed { signals: Vec<String> },
    /// Something that the agent follows happened.
    Signaled { signal: String, text: String },
    /// The mission was given to a colleague, who goes on with what others did.
    Assigned { colleague: String },
    /// The mission was taken away from its colleague.
    Unassigned,
    /// The human agreed to replace the objective of the mission by this one.
    Redefined { objective: String },
    /// The mission was completed.
    Completed { summary: String },
}
