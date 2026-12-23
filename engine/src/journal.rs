//! What happened during a mission.

use std::time::SystemTime;

use serde::{Deserialize, Serialize};

/// A dated [`Event`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// When it happened, as given to the engine by its caller.
    pub at: SystemTime,
    /// What happened.
    pub event: Event,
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
    /// The agent wrote a note. Those of humans are not logged.
    NoteSaved { title: String, text: String },
    /// The agent deleted a note.
    NoteDeleted { title: String },
    /// The agent was not allowed to change a note.
    NoteRejected { title: String, error: String },
    /// The brain failed to decide.
    BrainFailed { error: String },
    /// The agent used all its steps for this wake-up.
    StepLimitReached,
    /// The agent went to sleep.
    Slept { until: SystemTime },
    /// The mission was completed.
    Completed { summary: String },
}
