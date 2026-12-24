//! What decides the agent's next move.

use std::time::{Duration, SystemTime};

use uuid::Uuid;

use crate::{
    BoxError, Channel, Colleague, Entry, Memory, Mission, SignalInfo, SkillInfo, Sprint, State,
};

/// Chooses what an agent does next, typically by asking an LLM.
///
/// A brain only proposes: the [`Engine`](crate::Engine) checks each decision
/// before applying it.
pub trait Brain: Send {
    /// Picks the next decision. Called again after each action, with the
    /// result added to the journal.
    ///
    /// # Errors
    ///
    /// Any failure. The engine logs it and retries at a later wake-up.
    fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError>;
}

impl<B: Brain + ?Sized> Brain for Box<B> {
    fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
        (**self).decide(context)
    }
}

/// A mission that the colleague carries out besides a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionBrief {
    /// See [`Mission::id`].
    pub id: Uuid,
    /// See [`Mission::objective`].
    pub objective: String,
    /// What it is doing.
    pub state: State,
    /// The sprint that is running, if any.
    pub sprint: Option<Sprint>,
}

/// Everything a [`Brain`] knows when deciding.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    /// Current time.
    pub now: SystemTime,
    /// The colleague that the agent embodies, if it was
    /// [introduced](crate::Engine::introduce).
    pub colleague: Option<&'a Colleague>,
    /// The mission to carry out.
    pub mission: &'a Mission,
    /// In a conversation, the other missions of the colleague.
    pub missions: &'a [MissionBrief],
    /// What happened so far, oldest first.
    pub journal: &'a [Entry],
    /// The notes to keep in mind.
    pub memory: &'a Memory,
    /// In a mission, the notes of the conversation with its colleague: what it
    /// knows about the human, whatever the mission. They can't be changed from
    /// there.
    pub shared: &'a Memory,
    /// The skills that can be used.
    pub skills: &'a [SkillInfo],
    /// The signals that can be followed.
    pub signals: &'a [SignalInfo],
    /// The names of those that are followed.
    pub followed: &'a [String],
    /// The sprint that is running, if any.
    pub sprint: Option<&'a Sprint>,
    /// Shortest sleep allowed: a shorter one is extended.
    pub min_sleep: Duration,
}

/// The next move proposed by a [`Brain`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Run a skill.
    UseSkill {
        /// Name of the skill.
        skill: String,
        /// Input given to the skill.
        input: String,
    },
    /// Do nothing until the given time.
    SleepUntil(SystemTime),
    /// Do nothing until a human writes.
    Wait,
    /// Be woken up by these signals from now on, and no longer by others.
    Follow {
        /// Names of the signals.
        signals: Vec<String>,
    },
    /// Ask a question and wait for the answer.
    AskHuman {
        /// The question.
        question: String,
    },
    /// Write to the human, without waiting for a reply.
    Say {
        /// The message.
        text: String,
        /// Where to write it.
        channel: Channel,
    },
    /// Write a note, replacing the one with the same title.
    SaveNote {
        /// Title of the note.
        title: String,
        /// What to remember.
        text: String,
    },
    /// Delete a note that is no longer useful.
    DeleteNote {
        /// Title of the note.
        title: String,
    },
    /// Cut what is to do into steps, that the human sees. If a sprint is already
    /// running, this replaces its steps that are not done.
    PlanSprint {
        /// Their titles, in order.
        steps: Vec<String>,
    },
    /// The current step of the sprint is done: go on with the next one.
    FinishStep,
    /// Give up the sprint.
    StopSprint,
    /// The objective is reached: end the mission.
    Complete {
        /// What was achieved.
        summary: String,
    },
}
