use std::time::SystemTime;

use engine::{Channel, Engine, EngineError};

use super::SupervisorError;

/// What a human can do on a mission.
///
/// Replies name the `request` they are for, see
/// [`MissionView::pending_request`](crate::MissionView::pending_request): it
/// prevents approving something else than what was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Marks a draft as ready.
    Submit,
    /// Starts a pending mission.
    Activate,
    /// Suspends an active mission.
    Pause,
    /// Restarts a paused mission.
    Resume,
    /// Abandons a mission for good.
    Cancel,
    /// Accepts to run the skill that the agent asks for.
    Approve {
        /// The request replied to.
        request: usize,
    },
    /// Refuses to run the skill that the agent asks for.
    Deny {
        /// The request replied to.
        request: usize,
        /// Explanation given to the agent.
        reason: String,
    },
    /// Answers the question of the agent.
    Answer {
        /// The request replied to.
        request: usize,
        /// The answer.
        answer: String,
    },
    /// Writes to the agent, which is woken up to read it. It never approves
    /// anything.
    Say {
        /// The message.
        text: String,
        /// Where it is written, which is where the agent should reply.
        channel: Channel,
    },
    /// Writes a note that the agent must follow and can't change.
    SaveNote {
        /// Its title. A note with the same one is replaced.
        title: String,
        /// Its text.
        text: String,
    },
    /// Deletes a note, whoever wrote it.
    DeleteNote {
        /// Its title.
        title: String,
    },
}

impl Action {
    pub(super) fn apply(self, engine: &mut Engine, now: SystemTime) -> Result<(), SupervisorError> {
        match self {
            Self::Submit => engine.submit()?,
            Self::Activate => engine.activate()?,
            Self::Pause => engine.pause()?,
            Self::Resume => engine.resume()?,
            Self::Cancel => engine.cancel()?,
            Self::Approve { request } => {
                check(engine, request, EngineError::NoPendingApproval)?;
                engine.approve(now)?;
            }
            Self::Deny { request, reason } => {
                check(engine, request, EngineError::NoPendingApproval)?;
                engine.deny(now, reason)?;
            }
            Self::Answer { request, answer } => {
                check(engine, request, EngineError::NoPendingQuestion)?;
                engine.answer(now, answer)?;
            }
            Self::Say { text, channel } => engine.say(now, channel, text)?,
            Self::SaveNote { title, text } => engine.save_note(now, &title, &text)?,
            Self::DeleteNote { title } => engine.delete_note(&title)?,
        }
        Ok(())
    }
}

/// Checks that the engine waits for this request, or fails with `none` if it
/// waits for nothing.
fn check(engine: &Engine, request: usize, none: EngineError) -> Result<(), SupervisorError> {
    match engine.pending_request() {
        None => Err(none.into()),
        Some(pending) if pending == request => Ok(()),
        Some(_) => Err(SupervisorError::OutdatedRequest(request)),
    }
}
