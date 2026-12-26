//! What decides the agent's next move.

use std::time::{Duration, SystemTime};

use uuid::Uuid;

use crate::review::{Dossier, ReviewDecision};
use crate::{
    BoxError, Channel, Colleague, Entry, Memory, Mission, OpenProject, Project, Promise,
    SignalInfo, SkillInfo, Sprint, State,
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

    /// Reviews the work of an agent, as someone who knows nothing but the dossier.
    /// Called again after each [reading](ReviewDecision::Read).
    ///
    /// # Errors
    ///
    /// Any failure. This is the case by default.
    fn review(&mut self, _dossier: &Dossier<'_>) -> Result<ReviewDecision, BoxError> {
        Err("this agent can't review anything".into())
    }
}

impl<B: Brain + ?Sized> Brain for Box<B> {
    fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
        (**self).decide(context)
    }

    fn review(&mut self, dossier: &Dossier<'_>) -> Result<ReviewDecision, BoxError> {
        (**self).review(dossier)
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

/// What a colleague wrote to the human in the general channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// When it was written.
    pub at: SystemTime,
    /// The name of the colleague.
    pub author: String,
    /// What it says.
    pub text: String,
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
    /// In a conversation, the names of the other colleagues that hear the human in the
    /// general channel.
    pub others: &'a [String],
    /// In a conversation, what other colleagues already answered to the last message of the
    /// human that the agent got in the general channel, oldest first.
    pub replies: &'a [Reply],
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
    /// What the agent promised to the human and has yet to do, the oldest first.
    pub promises: &'a [Promise],
    /// Whether nobody asked for anything: the agent looks by itself at what could help
    /// the human. It can only read, write notes and send one message.
    pub is_round: bool,
    /// The projects of all colleagues, the latest active first.
    pub projects: &'a [Project],
    /// The one that the agent works on, if any.
    pub project: Option<&'a OpenProject>,
    /// How many times it can still ask for a review.
    pub reviews_left: usize,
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
    /// Promise something to the human. This replaces the promise with the same title.
    Promise {
        /// What to do.
        title: String,
        /// When to be woken up to work on it.
        start: SystemTime,
        /// When it must be done.
        due: SystemTime,
    },
    /// End a promise.
    EndPromise {
        /// Its title.
        title: String,
        /// Whether it is done, or else given up.
        is_kept: bool,
    },
    /// Work on a project from now on. It is created if none has this name.
    OpenProject {
        /// Its name.
        name: String,
    },
    /// Explain something to those who work on the project.
    NoteProject {
        /// What to tell them.
        text: String,
    },
    /// Have files reviewed by someone who did not make them.
    RequestReview {
        /// Their paths.
        files: Vec<String>,
    },
    /// The objective is reached: end the mission.
    Complete {
        /// What was achieved.
        summary: String,
    },
}
