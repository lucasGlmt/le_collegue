//! The loop that makes an agent proactive.

use std::convert::Infallible;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::BoxError;
use crate::promise::MAX_PROMISES;
use crate::review::{
    Document, Dossier, MAX_FILES, MAX_FINDINGS, MAX_READINGS, MAX_REVIEWS, Material, Reading,
    ReviewDecision, ReviewError,
};
use crate::{
    Activity, Author, Brain, Channel, Colleague, Context, Decision, Entry, Event, Memory,
    MemoryError, Mission, MissionBrief, MissionError, MissionStatus, OpenProject, Project,
    ProjectError, Promise, PromiseChange, PromiseError, Reply, Report, SignalInfo, Skill,
    SkillInfo, Snapshot, Sprint, SprintError, project, promise,
};

/// Finds what other colleagues answered to a message, from the time when it was got and its text.
type Replies = dyn Fn(SystemTime, &str) -> Vec<Reply> + Send;

/// Failures after which a review is given up, so that the agent goes on.
const MAX_REVIEW_FAILURES: usize = 3;
/// How long what others answered to a message still matters.
const REPLIES_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// Shortest sleep before the time of a promise, so that an agent does not run in circles.
const MIN_PROMISE_SLEEP: Duration = Duration::from_secs(60);
/// Longest message that a human can write, in characters.
pub const MAX_MESSAGE: usize = 4_000;

/// Errors returned by an [`Engine`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EngineError {
    /// An engine can only be created for an active mission.
    #[error("can't run a mission that is {0}")]
    MissionNotActive(MissionStatus),
    /// Two skills have the same name.
    #[error("a skill named {0:?} already exists")]
    DuplicateSkill(String),
    /// No skill run is waiting for an approval.
    #[error("no approval is pending")]
    NoPendingApproval,
    /// No question is waiting for an answer.
    #[error("no question is pending")]
    NoPendingQuestion,
    /// A message is blank or longer than [`MAX_MESSAGE`].
    #[error("a message must have between 1 and {MAX_MESSAGE} characters")]
    InvalidMessage,
    /// Nobody reads messages once the mission is over.
    #[error("the mission is {0}")]
    MissionOver(MissionStatus),
}

/// Safeguards applied to the brain's decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Maximum number of decisions per call to [`Engine::tick`]. Once reached,
    /// the agent is put to sleep for [`min_sleep`](Self::min_sleep).
    pub max_steps: u32,
    /// Same as [`max_steps`](Self::max_steps) while a [`Sprint`] runs. It is then
    /// stopped too.
    pub max_sprint_steps: u32,
    /// Shortest sleep allowed.
    pub min_sleep: Duration,
    /// Delay before retrying after a brain failure.
    pub retry_delay: Duration,
}

impl Default for Limits {
    /// 10 steps per wake-up, 100 with a sprint, and at least one minute of sleep or before retrying.
    fn default() -> Self {
        Self {
            max_steps: 10,
            max_sprint_steps: 100,
            min_sleep: Duration::from_secs(60),
            retry_delay: Duration::from_secs(60),
        }
    }
}

/// What an [`Engine`] is doing, and so what it needs from its caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Will act at the next [`tick`](Engine::tick).
    Ready,
    /// Nothing to do before `until`.
    Sleeping {
        /// Next wake-up.
        until: SystemTime,
    },
    /// Waiting for [`approve`](Engine::approve) or [`deny`](Engine::deny).
    AwaitingApproval {
        /// Name of the skill to run.
        skill: String,
        /// Input it would be given.
        input: String,
    },
    /// Waiting for [`answer`](Engine::answer).
    AwaitingAnswer {
        /// The question asked.
        question: String,
    },
    /// Nothing to do until a human [writes](Engine::say).
    Idle,
    /// The mission is active, but [given](Engine::assign) to nobody.
    Unassigned,
    /// The mission is paused or over.
    Inactive(MissionStatus),
}

type FindProject = dyn Fn(&str) -> Result<Project, BoxError> + Send;

/// Runs one mission: wakes up, asks the [`Brain`] what to do, applies it, logs
/// it, and goes back to sleep.
///
/// The engine never reads the clock nor waits by itself: the caller gives the
/// time to [`tick`](Self::tick) and uses the returned [`State`] to know when to
/// call it again. The journal is kept in memory and is never truncated: use
/// [`tick_with`](Self::tick_with) and [`snapshot`](Self::snapshot) to save it.
///
/// ```
/// use std::time::{Duration, SystemTime};
/// use engine::{BoxError, Brain, Colleague, Context, Decision, Engine, Mission, State};
///
/// struct Lazy;
///
/// impl Brain for Lazy {
///     fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
///         Ok(Decision::SleepUntil(context.now + Duration::from_secs(3600)))
///     }
/// }
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let ada = Colleague::new("Ada")?;
/// let mut mission = Mission::new(ada.id(), "Rest")?;
/// mission.submit()?;
/// mission.activate()?;
///
/// let mut engine = Engine::new(mission, Lazy)?;
/// let now = SystemTime::now();
/// let until = now + Duration::from_secs(3600);
/// assert_eq!(engine.tick(now), State::Sleeping { until });
/// # Ok(())
/// # }
/// ```
pub struct Engine {
    mission: Mission,
    /// Not in the snapshot: it lives apart from its missions.
    colleague: Option<Colleague>,
    /// Lists the other missions of the colleague.
    missions: Box<dyn Fn() -> Vec<MissionBrief> + Send>,
    /// Lists the names of the other colleagues.
    others: Box<dyn Fn() -> Vec<String> + Send>,
    /// Lists what they answered to a message of the general channel.
    replies: Box<Replies>,
    /// Reads what a colleague knows, whatever the mission.
    shared: Box<dyn Fn(Uuid) -> Memory + Send>,
    /// Lists what can be followed.
    signals: Box<dyn Fn(Option<Uuid>) -> Vec<SignalInfo> + Send>,
    /// Lists all projects, the latest active first.
    projects: Box<dyn Fn() -> Vec<Project> + Send>,
    /// Reads a project, unless it was deleted.
    project: Box<dyn Fn(Uuid) -> Option<OpenProject> + Send>,
    /// Finds a project by name, or creates it.
    find_project: Box<FindProject>,
    /// What reviewers need, if there can be any.
    reviews: Option<Reviews>,
    /// What the current reviewer looks at. Read again after a restart.
    material: Option<Material>,
    /// Tells until when a colleague can't spend anything more, if so.
    budget: Box<dyn Fn(Uuid, SystemTime) -> Option<SystemTime> + Send>,
    brain: Box<dyn Brain>,
    skills: Vec<Box<dyn Skill>>,
    /// How many of them are always there. The others come from `tools`.
    fixed: usize,
    tools: Box<dyn Fn(Uuid) -> Vec<Box<dyn Skill>> + Send>,
    /// Same order as `skills`. Read once, so that a skill can't change its name
    /// or its need for approval afterwards.
    infos: Vec<SkillInfo>,
    limits: Limits,
    journal: Vec<Entry>,
    memory: Memory,
    /// Never `Inactive` nor `Unassigned`: these are derived from the mission by
    /// `state()`.
    state: State,
    /// The skill and the input that were just approved, if it is long to run. Not in the
    /// snapshot: rather never run than run twice.
    approved: Option<(String, String)>,
}

/// Reads the whole history of a project, and shows a file.
struct Reviews {
    history: Box<dyn Fn(Uuid) -> Vec<Activity> + Send>,
    document: Box<Show>,
    source: Box<ShowSource>,
}

/// Shows a file read for a project, as it was then.
type ShowSource = dyn Fn(Uuid, &str) -> Result<Document, BoxError> + Send;

/// Shows a file.
type Show = dyn Fn(&str) -> Result<Document, BoxError> + Send;

impl Engine {
    /// Creates an engine without any skill, with the default [`Limits`].
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::MissionNotActive`] if `mission` is not active.
    pub fn new(mission: Mission, brain: impl Brain + 'static) -> Result<Self, EngineError> {
        if mission.status() != MissionStatus::Active {
            return Err(EngineError::MissionNotActive(mission.status()));
        }

        Ok(Self::restore(
            Snapshot::new(mission, State::Ready, Vec::new()),
            brain,
        ))
    }

    /// Resumes an engine from a [`snapshot`](Self::snapshot), whatever the
    /// status of its mission.
    ///
    /// Skills and limits are not part of the snapshot: they must be given again.
    /// An agent whose wake-up time has passed acts at the next tick.
    pub fn restore(snapshot: Snapshot, brain: impl Brain + 'static) -> Self {
        let (mission, state, journal, memory) = snapshot.into_parts();
        let state = match state {
            // Not produced by `snapshot`, and would block the engine forever.
            State::Inactive(_) | State::Unassigned => State::Ready,
            state => state,
        };

        Self {
            mission,
            colleague: None,
            missions: Box::new(Vec::new),
            others: Box::new(Vec::new),
            replies: Box::new(|_, _| Vec::new()),
            shared: Box::new(|_| Memory::default()),
            signals: Box::new(|_| Vec::new()),
            projects: Box::new(Vec::new),
            project: Box::new(|_| None),
            find_project: Box::new(|name| Ok(Project::new(name)?)),
            reviews: None,
            material: None,
            budget: Box::new(|_, _| None),
            brain: Box::new(brain),
            skills: Vec::new(),
            fixed: 0,
            tools: Box::new(|_| Vec::new()),
            infos: Vec::new(),
            limits: Limits::default(),
            journal,
            memory,
            state,
            approved: None,
        }
    }

    /// Copies what is needed to [`restore`](Self::restore) this engine later.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot::new(
            self.mission.clone(),
            self.state.clone(),
            self.journal.clone(),
        )
        .with_memory(self.memory.clone())
    }

    /// Makes a skill available to the agent.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::DuplicateSkill`] if the name is already taken.
    pub fn with_skill(mut self, skill: impl Skill + 'static) -> Result<Self, EngineError> {
        let info = info(&skill);
        if self.infos.iter().any(|other| other.name == info.name) {
            return Err(EngineError::DuplicateSkill(info.name));
        }

        self.infos.push(info);
        self.skills.push(Box::new(skill));
        self.fixed = self.skills.len();
        Ok(self)
    }

    /// Lets the agent use skills that may come and go: `tools` lists those of its
    /// colleague, before each decision and each use. Those with the name of another skill
    /// are left out.
    pub fn with_tools(
        mut self,
        tools: impl Fn(Uuid) -> Vec<Box<dyn Skill>> + Send + 'static,
    ) -> Self {
        self.tools = Box::new(tools);
        self
    }

    fn find_tools(&mut self) {
        self.skills.truncate(self.fixed);
        self.infos.truncate(self.fixed);
        let Some(colleague) = self.mission.colleague_id() else {
            return;
        };
        for skill in (self.tools)(colleague) {
            let info = info(&*skill);
            if self.infos.iter().all(|other| other.name != info.name) {
                self.infos.push(info);
                self.skills.push(skill);
            }
        }
    }

    /// Lets the agent see the other missions of its colleague, listed before each
    /// decision. Meant for conversations.
    pub fn with_missions(
        mut self,
        missions: impl Fn() -> Vec<MissionBrief> + Send + 'static,
    ) -> Self {
        self.missions = Box::new(missions);
        self
    }

    /// Lets the agent know the names of the other colleagues that hear the human in the
    /// general channel, listed before each decision. Meant for conversations.
    pub fn with_others(mut self, others: impl Fn() -> Vec<String> + Send + 'static) -> Self {
        self.others = Box::new(others);
        self
    }

    /// Lets the agent see what the others already answered to the message that it got in the
    /// general channel, read before each decision. `replies` is given the time when the agent
    /// got it, and its text. Meant for conversations.
    pub fn with_replies(
        mut self,
        replies: impl Fn(SystemTime, &str) -> Vec<Reply> + Send + 'static,
    ) -> Self {
        self.replies = Box::new(replies);
        self
    }

    /// What the others answered to the last message that the agent got in the general channel,
    /// unless it is old.
    fn replies(&self, now: SystemTime) -> Vec<Reply> {
        let heard = self
            .journal
            .iter()
            .rev()
            .find_map(|entry| match &entry.event {
                Event::HumanSaid {
                    text,
                    channel: Channel::General,
                } => Some((entry.at, text)),
                _ => None,
            });
        match heard {
            Some((at, text)) if now.duration_since(at).is_ok_and(|age| age < REPLIES_AGE) => {
                (self.replies)(at, text)
            }
            _ => Vec::new(),
        }
    }

    /// Lets the agent see what its colleague knows whatever the mission: the notes
    /// of its conversation, read before each decision. `shared` is given the id
    /// of the colleague, which may change. Meant for missions, not for
    /// conversations.
    pub fn with_shared_memory(mut self, shared: impl Fn(Uuid) -> Memory + Send + 'static) -> Self {
        self.shared = Box::new(shared);
        self
    }

    /// Lets the agent follow what happens outside: `signals` lists what its colleague,
    /// if any, can follow, before each decision. The caller must then [tell](Self::signal) it when they happen.
    pub fn with_signals(
        mut self,
        signals: impl Fn(Option<Uuid>) -> Vec<SignalInfo> + Send + 'static,
    ) -> Self {
        self.signals = Box::new(signals);
        self
    }

    /// Lets the agent work on projects with others: `projects` lists them, the latest
    /// active first, and `project` reads one with its history, before each decision.
    /// `find` finds the one that [has a name](Project::is_named), or creates it: others may
    /// do the same meanwhile, and must get the same one.
    ///
    /// The caller must save what agents do in them: see [`project::trace`].
    pub fn with_projects(
        mut self,
        projects: impl Fn() -> Vec<Project> + Send + 'static,
        project: impl Fn(Uuid) -> Option<OpenProject> + Send + 'static,
        find: impl Fn(&str) -> Result<Project, BoxError> + Send + 'static,
    ) -> Self {
        self.projects = Box::new(projects);
        self.project = Box::new(project);
        self.find_project = Box::new(find);
        self
    }

    /// Lets the agent have its files [reviewed](crate::review) when it works on a
    /// project: `history` reads all that was done in it, `document` shows a file, and
    /// `source` one that was read for this project.
    pub fn with_reviews(
        mut self,
        history: impl Fn(Uuid) -> Vec<Activity> + Send + 'static,
        document: impl Fn(&str) -> Result<Document, BoxError> + Send + 'static,
        source: impl Fn(Uuid, &str) -> Result<Document, BoxError> + Send + 'static,
    ) -> Self {
        self.reviews = Some(Reviews {
            history: Box::new(history),
            document: Box::new(document),
            source: Box::new(source),
        });
        self
    }

    /// Position in the journal of the start of the review that is running, if any.
    fn review(&self) -> Option<usize> {
        let mut entries = self.journal.iter().enumerate().rev();
        entries
            .find_map(|(position, entry)| match entry.event {
                Event::ReviewStarted { .. } => Some(Some(position)),
                Event::Reviewed { .. }
                | Event::ReviewStopped { .. }
                | Event::Assigned { .. }
                | Event::Unassigned
                | Event::Redefined { .. } => Some(None),
                _ => None,
            })
            .flatten()
    }

    /// How many reviews can still be asked for, since the human spoke or the agent
    /// rested.
    fn reviews_left(&self) -> usize {
        let events = self.journal.iter().rev().map(|entry| &entry.event);
        let done = events
            .take_while(|event| {
                !matches!(
                    event,
                    Event::HumanSaid { .. }
                        | Event::HumanAnswered { .. }
                        | Event::Requested { .. }
                        | Event::Redefined { .. }
                        | Event::Slept { .. }
                        | Event::Idled
                )
            })
            .filter(|event| matches!(event, Event::Reviewed { .. }))
            .count();
        MAX_REVIEWS.saturating_sub(done)
    }

    /// The id of the project that the agent works on, if any. It may have been
    /// deleted since.
    pub fn project(&self) -> Option<Uuid> {
        project::current(&self.mission, &self.journal)
    }

    /// The names of the signals that the agent follows.
    pub fn followed(&self) -> &[String] {
        let mut events = self.journal.iter().rev().map(|entry| &entry.event);
        events
            .find_map(|event| match event {
                Event::Followed { signals } => Some(signals.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// The sprint that is running, if any.
    pub fn sprint(&self) -> Option<&Sprint> {
        let mut events = self.journal.iter().rev().map(|entry| &entry.event);
        let last = events.find_map(|event| match event {
            Event::SprintChanged { sprint } => Some(sprint),
            _ => None,
        });
        last.filter(|sprint| sprint.is_running())
    }

    /// What the agent promised to the human and has yet to do, the oldest first.
    pub fn promises(&self) -> &[Promise] {
        let mut events = self.journal.iter().rev().map(|entry| &entry.event);
        events
            .find_map(|event| match event {
                Event::PromiseChanged { open, .. } => Some(open.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// Lets the agent look by itself at what could help the human, at the next tick. It
    /// can only read, and write a single message: anything more needs the agreement of
    /// the human. Then it rests as it did before.
    ///
    /// Returns `false`, doing nothing, if this is not a conversation or if the agent is not
    /// resting.
    pub fn start_round(&mut self, now: SystemTime) -> bool {
        let is_resting = match self.state() {
            State::Idle => true,
            State::Sleeping { .. } => !self.is_out_of_budget(),
            _ => false,
        };
        if !is_resting || !self.mission.is_conversation() {
            return false;
        }
        self.log(now, Event::RoundStarted);
        self.state = State::Ready;
        true
    }

    /// Position in the journal of the start of the round that is running, if any.
    fn round(&self) -> Option<usize> {
        let mut entries = self.journal.iter().enumerate().rev();
        entries
            .find_map(|(position, entry)| match entry.event {
                Event::RoundStarted => Some(Some(position)),
                Event::HumanSaid { .. }
                | Event::AgentSaid { .. }
                | Event::Slept { .. }
                | Event::Idled
                | Event::OutOfBudget { .. } => Some(None),
                _ => None,
            })
            .flatten()
    }

    /// Goes back to what the agent did before the round that started there.
    fn end_round(&mut self, now: SystemTime, start: usize) {
        let mut before = self.journal[..start].iter().rev();
        let slept = before.find_map(|entry| match entry.event {
            Event::Slept { until } => Some(Some(until)),
            Event::Idled => Some(None),
            _ => None,
        });
        match slept.flatten() {
            Some(until) => self.sleep(now, until),
            None => self.rest(now),
        }
    }

    /// Tells the agent that something happened. If it follows this signal, it reads it
    /// at the next tick, even if it was sleeping. Otherwise, or if the mission is not
    /// active, this does nothing.
    ///
    /// An agent waiting for a human, or that reached its [budget](Self::with_budget),
    /// reads it once it can act again.
    pub fn signal(&mut self, now: SystemTime, signal: &str, text: impl Into<String>) {
        let is_followed = self.followed().iter().any(|name| name == signal);
        // It may not be allowed to know anymore.
        let is_known = || {
            let signals = (self.signals)(self.mission.colleague_id());
            signals.iter().any(|known| known.name == signal)
        };
        if !is_followed || !is_known() || self.mission.status() != MissionStatus::Active {
            return;
        }
        let can_act = match self.state {
            State::Sleeping { .. } => !self.is_out_of_budget(),
            State::Idle => true,
            _ => false,
        };
        self.log(
            now,
            Event::Signaled {
                signal: signal.into(),
                text: text.into(),
            },
        );
        if can_act {
            self.state = State::Ready;
        }
    }

    /// Limits what the agent spends. Before each decision, `budget` is given the
    /// id of its colleague and the time. If it answers with a later one, the agent
    /// does nothing until then: the brain is not asked anything.
    pub fn with_budget(
        mut self,
        budget: impl Fn(Uuid, SystemTime) -> Option<SystemTime> + Send + 'static,
    ) -> Self {
        self.budget = Box::new(budget);
        self
    }

    /// Lets the agent act again at the next tick if it was stopped by its
    /// [budget](Self::with_budget), because this one has changed.
    pub fn reconsider_budget(&mut self) {
        if self.is_out_of_budget() {
            self.state = State::Ready;
        }
    }

    fn is_out_of_budget(&self) -> bool {
        // Reports may have been logged since.
        let State::Sleeping { until } = self.state else {
            return false;
        };
        self.journal
            .iter()
            .rev()
            .any(|entry| entry.event == Event::OutOfBudget { until })
    }

    /// Tells the agent who it is, or what changed about it: it takes it into
    /// account at its next decision, without being woken up.
    ///
    /// This is not part of the snapshot, and must be done again after
    /// [`restore`](Self::restore). It is ignored if the mission is in charge of
    /// someone else.
    pub fn introduce(&mut self, colleague: Colleague) {
        if self.mission.colleague_id() == Some(colleague.id()) {
            self.colleague = Some(colleague);
        }
    }

    /// Replaces what decides, from the next decision on.
    pub fn replace_brain(&mut self, brain: Box<dyn Brain>) {
        self.brain = brain;
    }

    /// Replaces all skills, if none has the same name as another.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::DuplicateSkill`]. The previous skills are then kept.
    pub fn replace_skills(&mut self, skills: Vec<Box<dyn Skill>>) -> Result<(), EngineError> {
        let infos: Vec<_> = skills.iter().map(|skill| info(&**skill)).collect();
        for (index, info) in infos.iter().enumerate() {
            if infos[..index].iter().any(|other| other.name == info.name) {
                return Err(EngineError::DuplicateSkill(info.name.clone()));
            }
        }
        self.infos = infos;
        self.fixed = skills.len();
        self.skills = skills;
        Ok(())
    }

    /// Replaces the default limits.
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Lets the agent act if it has to, until it sleeps, needs a human or
    /// completes its mission.
    ///
    /// Does nothing if the agent is still sleeping, waiting for a human or
    /// inactive, so it can be called at any time.
    pub fn tick(&mut self, now: SystemTime) -> State {
        match self.tick_with(now, |_| Ok::<_, Infallible>(())) {
            Ok(state) => state,
        }
    }

    /// Same as [`tick`](Self::tick), calling `after_step` each time the journal
    /// has changed.
    ///
    /// Use it to save a [`snapshot`](Self::snapshot) as soon as possible: if the
    /// program stops, what was done since the last one is forgotten, and may be
    /// done again.
    ///
    /// ```no_run
    /// # fn save(snapshot: engine::Snapshot) -> std::io::Result<()> { Ok(()) }
    /// # fn example(mut engine: engine::Engine) -> std::io::Result<()> {
    /// let now = std::time::SystemTime::now();
    /// engine.tick_with(now, |engine| save(engine.snapshot()))?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Any error of `after_step`. The agent stops acting immediately, and
    /// continues at the next tick.
    pub fn tick_with<E>(
        &mut self,
        now: SystemTime,
        mut after_step: impl FnMut(&Self) -> Result<(), E>,
    ) -> Result<State, E> {
        if self.run_approved(now) {
            after_step(self)?;
        }
        match self.state() {
            State::Ready => {}
            State::Sleeping { until } if until <= now => self.state = State::Ready,
            state => return Ok(state),
        }

        // Those of a sprint are not counted with the others: it may start late, and
        // something is left to do after it.
        let (mut steps, mut sprint_steps) = (0, 0);
        while steps < self.limits.max_steps && sprint_steps < self.limits.max_sprint_steps {
            match self.sprint() {
                // It ends by itself soon enough.
                _ if self.review().is_some() => {}
                Some(_) => sprint_steps += 1,
                None => steps += 1,
            }
            let colleague = self.mission.colleague_id();
            let until = colleague.and_then(|id| (self.budget)(id, now));
            if let Some(until) = until.filter(|until| *until > now) {
                self.log(now, Event::OutOfBudget { until });
                self.state = State::Sleeping { until };
            } else {
                self.step(now);
            }
            after_step(self)?;
            let state = self.state();
            if state != State::Ready {
                return Ok(state);
            }
        }

        self.log(now, Event::StepLimitReached);
        if let Some(start) = self.round() {
            self.end_round(now, start);
            after_step(self)?;
            return Ok(self.state());
        }
        // Without any, there is nothing to stop.
        let _ = self.change_sprint(now, Sprint::stop);
        self.sleep(now, now);
        after_step(self)?;
        Ok(self.state())
    }

    /// Approves the pending skill run and runs it immediately, unless it is
    /// [long](Skill::is_long): [`run_approved`](Self::run_approved) must then be called next.
    ///
    /// A failure of the skill itself is logged, not returned.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NoPendingApproval`] if nothing is pending.
    pub fn approve(&mut self, now: SystemTime) -> Result<(), EngineError> {
        let State::AwaitingApproval { skill, input } = self.state() else {
            return Err(EngineError::NoPendingApproval);
        };

        self.state = State::Ready;
        self.log(
            now,
            Event::ApprovalGranted {
                skill: skill.clone(),
                input: input.clone(),
            },
        );
        self.find_tools();
        let known = self.infos.iter().position(|info| info.name == skill);
        if known.is_some_and(|index| self.skills[index].is_long()) {
            self.approved = Some((skill, input));
        } else {
            self.run_skill(now, skill, input);
        }
        Ok(())
    }

    /// Runs the long skill that was just approved, if any. Returns whether there was one.
    pub fn run_approved(&mut self, now: SystemTime) -> bool {
        let Some((skill, input)) = self.approved.take() else {
            return false;
        };
        self.run_skill(now, skill, input);
        true
    }

    /// Refuses the pending skill run. The brain will see the reason.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NoPendingApproval`] if nothing is pending.
    pub fn deny(&mut self, now: SystemTime, reason: impl Into<String>) -> Result<(), EngineError> {
        let State::AwaitingApproval { skill, input } = self.state() else {
            return Err(EngineError::NoPendingApproval);
        };

        self.abandon();
        self.state = State::Ready;
        self.log(
            now,
            Event::ApprovalDenied {
                skill,
                input,
                reason: reason.into(),
            },
        );
        Ok(())
    }

    /// Answers the pending question.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NoPendingQuestion`] if nothing is pending.
    pub fn answer(
        &mut self,
        now: SystemTime,
        answer: impl Into<String>,
    ) -> Result<(), EngineError> {
        let State::AwaitingAnswer { question } = self.state() else {
            return Err(EngineError::NoPendingQuestion);
        };

        self.state = State::Ready;
        self.log(
            now,
            Event::HumanAnswered {
                question,
                answer: answer.into(),
            },
        );
        Ok(())
    }

    /// Writes to the agent, which reads it at the next tick even if it was
    /// sleeping. If it was waiting for an answer, it no longer does: the brain
    /// sees the question and the message, and may ask again.
    ///
    /// A message never replies to a request for approval: the agent reads it
    /// after [`approve`](Self::approve) or [`deny`](Self::deny). Likewise, it is
    /// read once the mission is active.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidMessage`] or [`EngineError::MissionOver`].
    pub fn say(
        &mut self,
        now: SystemTime,
        channel: Channel,
        text: impl Into<String>,
    ) -> Result<(), EngineError> {
        let text = text.into();
        check_message(&text)?;
        self.hear(now, Event::HumanSaid { text, channel })
    }

    /// Same as [`say`](Self::say), for what the human asked elsewhere: in the
    /// conversation with the colleague in charge of this mission.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidMessage`] or [`EngineError::MissionOver`].
    pub fn request(&mut self, now: SystemTime, text: impl Into<String>) -> Result<(), EngineError> {
        let text = text.into();
        check_message(&text)?;
        self.hear(now, Event::Requested { text })
    }

    /// Adds to a conversation what another mission of the colleague told the
    /// human. The agent knows it from its next decision, without being woken up.
    pub fn report(
        &mut self,
        now: SystemTime,
        mission: Uuid,
        objective: impl Into<String>,
        report: Report,
    ) {
        let objective = objective.into();
        self.log(
            now,
            Event::MissionReported {
                mission,
                objective,
                report,
            },
        );
    }

    /// Opens the project that the human refers to, so that the agent can't mistake it for
    /// another. It chooses by itself if there are several.
    fn open_referred(&mut self, now: SystemTime, text: &str) {
        if !text.contains('/') {
            return;
        }
        let projects = (self.projects)();
        if let [project] = project::referred(text, &projects)[..]
            && self.project() != Some(project.id)
        {
            let project = project.clone();
            self.log(now, Event::ProjectOpened { project });
        }
    }

    /// Logs a message, and wakes up the agent to read it.
    fn hear(&mut self, now: SystemTime, message: Event) -> Result<(), EngineError> {
        let status = self.mission.status();
        if status.is_terminal() {
            return Err(EngineError::MissionOver(status));
        }
        let text = match &message {
            Event::HumanSaid { text, .. } | Event::Requested { text } => text.clone(),
            _ => String::new(),
        };
        self.log(now, message);
        if !matches!(self.state, State::AwaitingApproval { .. }) {
            self.state = State::Ready;
            self.open_referred(now, &text);
        }
        Ok(())
    }

    /// Writes a note as a human: an instruction that the agent keeps in mind and
    /// can't change. It takes it into account at its next decision, without
    /// being woken up.
    ///
    /// # Errors
    ///
    /// See [`Memory::save`].
    pub fn save_note(
        &mut self,
        now: SystemTime,
        title: &str,
        text: &str,
    ) -> Result<(), MemoryError> {
        self.memory.save(now, Author::Human, title, text)
    }

    /// Deletes a note as a human, whoever wrote it.
    ///
    /// # Errors
    ///
    /// See [`Memory::delete`].
    pub fn delete_note(&mut self, title: &str) -> Result<(), MemoryError> {
        self.memory.delete(Author::Human, title)
    }

    /// Submits a mission restored as a draft.
    ///
    /// # Errors
    ///
    /// See [`Mission::submit`].
    pub fn submit(&mut self) -> Result<(), MissionError> {
        self.mission.submit()
    }

    /// Activates a pending mission: the agent acts from the next tick.
    ///
    /// # Errors
    ///
    /// See [`Mission::activate`].
    pub fn activate(&mut self) -> Result<(), MissionError> {
        self.mission.activate()
    }

    /// Pauses the mission. A pending wake-up, approval or question is kept.
    ///
    /// # Errors
    ///
    /// See [`Mission::pause`].
    pub fn pause(&mut self) -> Result<(), MissionError> {
        self.mission.pause()?;
        // It may last: others must not wait for it.
        self.abandon();
        Ok(())
    }

    /// Resumes the mission where it was paused.
    ///
    /// # Errors
    ///
    /// See [`Mission::resume`].
    pub fn resume(&mut self) -> Result<(), MissionError> {
        self.mission.resume()
    }

    /// Gives the mission to a colleague, or to nobody. The journal and the notes
    /// are kept, but not a request for approval: it was made by someone else, so
    /// the next colleague has to ask again.
    ///
    /// Skills may depend on the colleague: see
    /// [`replace_skills`](Self::replace_skills).
    ///
    /// # Errors
    ///
    /// See [`Mission::assign`].
    pub fn assign(
        &mut self,
        now: SystemTime,
        colleague: Option<&Colleague>,
    ) -> Result<(), MissionError> {
        let previous = self.mission.colleague_id();
        self.mission.assign(colleague.map(Colleague::id))?;
        if self.mission.colleague_id() == previous {
            return Ok(());
        }
        self.colleague = colleague.cloned();
        self.abandon();

        // The next one has its own budget.
        if matches!(self.state, State::AwaitingApproval { .. }) || self.is_out_of_budget() {
            self.state = State::Ready;
        }
        let event = match colleague {
            Some(colleague) => Event::Assigned {
                colleague: colleague.name().into(),
            },
            None => Event::Unassigned,
        };
        self.log(now, event);
        Ok(())
    }

    /// Replaces the objective of the mission. The agent reads it at the next tick,
    /// even if it was sleeping or waiting for a human: what it asked may no longer
    /// make sense, so it has to ask again. The journal and the notes are kept.
    ///
    /// # Errors
    ///
    /// See [`Mission::redefine`].
    pub fn redefine(
        &mut self,
        now: SystemTime,
        objective: impl Into<String>,
    ) -> Result<(), MissionError> {
        let objective = objective.into();
        self.mission.redefine(objective.clone())?;
        self.abandon();
        self.state = State::Ready;
        self.log(now, Event::Redefined { objective });
        Ok(())
    }

    /// Cancels the mission for good.
    ///
    /// # Errors
    ///
    /// See [`Mission::cancel`].
    pub fn cancel(&mut self) -> Result<(), MissionError> {
        self.mission.cancel()?;
        self.abandon();
        Ok(())
    }

    /// What the engine is doing.
    pub fn state(&self) -> State {
        match self.mission.status() {
            MissionStatus::Active if self.mission.colleague_id().is_none() => State::Unassigned,
            MissionStatus::Active => self.state.clone(),
            status => State::Inactive(status),
        }
    }

    /// Position in the journal of the approval or the answer being waited for.
    /// It identifies the request, to be sure to reply to the right one.
    pub fn pending_request(&self) -> Option<usize> {
        match self.state() {
            State::AwaitingApproval { .. } | State::AwaitingAnswer { .. } => {
                self.journal.iter().rposition(|entry| {
                    matches!(
                        entry.event,
                        Event::ApprovalRequested { .. } | Event::HumanAsked { .. }
                    )
                })
            }
            _ => None,
        }
    }

    /// The mission being run.
    pub fn mission(&self) -> &Mission {
        &self.mission
    }

    /// What happened so far, oldest first.
    pub fn journal(&self) -> &[Entry] {
        &self.journal
    }

    /// The notes kept in mind by the agent.
    pub fn memory(&self) -> &Memory {
        &self.memory
    }

    /// Asks the brain for one decision and applies it.
    fn step(&mut self, now: SystemTime) {
        self.find_tools();
        if let Some(start) = self.review() {
            return self.step_review(now, start);
        }
        let round = self.round();
        let missions = (self.missions)();
        let others = (self.others)();
        let replies = self.replies(now);
        let shared = self.mission.colleague_id().map(&self.shared);
        let skills: Vec<_> = std::iter::zip(&self.skills, &self.infos)
            .filter(|(skill, _)| skill.is_available())
            .filter(|(skill, _)| round.is_none() || skill.is_read_only())
            .map(|(_, info)| info.clone())
            .collect();
        let signals = (self.signals)(self.mission.colleague_id());
        let followed = self.followed().to_vec();
        let sprint = self.sprint().cloned();
        let projects = (self.projects)();
        let project = self.project().and_then(|id| (self.project)(id));
        let reviews_left = match (&project, &self.reviews) {
            (Some(_), Some(_)) => self.reviews_left(),
            _ => 0,
        };
        let promises = self.promises().to_vec();
        let decision = self.brain.decide(&Context {
            now,
            colleague: self.colleague.as_ref(),
            mission: &self.mission,
            missions: &missions,
            others: &others,
            replies: &replies,
            journal: &self.journal,
            memory: &self.memory,
            shared: &shared.unwrap_or_default(),
            skills: &skills,
            signals: &signals,
            followed: &followed,
            sprint: sprint.as_ref(),
            promises: &promises,
            is_round: round.is_some(),
            projects: &projects,
            project: project.as_ref(),
            reviews_left,
            min_sleep: self.limits.min_sleep,
        });
        let known: Vec<_> = signals.into_iter().map(|signal| signal.name).collect();

        if let Some(start) = round {
            return self.step_round(now, start, decision);
        }
        match decision {
            Ok(Decision::UseSkill { skill, input }) => {
                let sensitive = self
                    .infos
                    .iter()
                    .position(|info| info.name == skill && info.requires_approval)
                    .filter(|index| !self.skills[*index].is_approved(&input));
                if let Some(index) = sensitive {
                    if let Err(error) = self.skills[index].check(&input) {
                        let error = error.to_string();
                        self.log(
                            now,
                            Event::SkillFailed {
                                skill,
                                input,
                                error,
                            },
                        );
                        return;
                    }
                    self.log(
                        now,
                        Event::ApprovalRequested {
                            skill: skill.clone(),
                            input: input.clone(),
                        },
                    );
                    self.state = State::AwaitingApproval { skill, input };
                } else {
                    self.run_skill(now, skill, input);
                }
            }
            Ok(Decision::SleepUntil(until)) => self.sleep(now, until),
            Ok(Decision::AskHuman { question }) => {
                self.log(
                    now,
                    Event::HumanAsked {
                        question: question.clone(),
                    },
                );
                self.state = State::AwaitingAnswer { question };
            }
            Ok(Decision::Say { text, channel }) => {
                self.log(now, Event::AgentSaid { text, channel });
            }
            Ok(Decision::Wait) => self.rest(now),
            Ok(Decision::Follow { mut signals }) => {
                signals.retain(|name| known.contains(name));
                self.log(now, Event::Followed { signals });
            }
            Ok(Decision::SaveNote { title, text }) => self.write_note(now, title, text),
            Ok(Decision::DeleteNote { title }) => self.erase_note(now, title),
            Ok(Decision::Promise { title, start, due }) => {
                if let Err(error) = self.promise(now, &title, start, due) {
                    self.brain_failed(now, &error);
                }
            }
            Ok(Decision::EndPromise { title, is_kept }) => {
                if let Err(error) = self.end_promise(now, &title, is_kept) {
                    self.brain_failed(now, &error);
                }
            }
            Ok(Decision::PlanSprint { steps }) => {
                let planned = match self.sprint() {
                    Some(_) => self.change_sprint(now, |sprint| sprint.replan(&steps)),
                    None => Sprint::new(self.journal.len(), &steps)
                        .map(|sprint| self.log(now, Event::SprintChanged { sprint })),
                };
                if let Err(error) = planned {
                    self.brain_failed(now, &error);
                }
            }
            Ok(Decision::FinishStep) => {
                if let Err(error) = self.change_sprint(now, Sprint::finish_step) {
                    self.brain_failed(now, &error);
                }
            }
            Ok(Decision::StopSprint) => {
                if let Err(error) = self.change_sprint(now, Sprint::stop) {
                    self.brain_failed(now, &error);
                }
            }
            // Not among `projects`: others may have created it while the brain was thinking.
            Ok(Decision::OpenProject { name }) => match (self.find_project)(&name) {
                Ok(project) => self.log(now, Event::ProjectOpened { project }),
                Err(error) => self.brain_failed(now, &*error),
            },
            Ok(Decision::NoteProject { text }) => {
                let checked = match text.trim() {
                    "" => Err(ProjectError::BlankNote),
                    _ if project.is_none() => Err(ProjectError::NotOpen),
                    text => Ok(text.to_owned()),
                };
                match checked {
                    Ok(text) => self.log(now, Event::ProjectNoted { text }),
                    Err(error) => self.brain_failed(now, &error),
                }
            }
            Ok(Decision::RequestReview { files }) => {
                let mut files: Vec<_> = files.iter().map(|path| path.trim().to_owned()).collect();
                files.retain(|path| !path.is_empty());
                let checked = match () {
                    () if files.is_empty() || files.len() > MAX_FILES => {
                        Err(ReviewError::InvalidFiles)
                    }
                    () if project.is_none() || self.reviews.is_none() => {
                        Err(ReviewError::NoProject)
                    }
                    () if reviews_left == 0 => Err(ReviewError::TooMany),
                    () => Ok(()),
                };
                if let Err(error) = checked {
                    return self.brain_failed(now, &error);
                }
                match self.gather(&files) {
                    Ok(material) => {
                        self.material = Some(material);
                        self.log(now, Event::ReviewStarted { files });
                    }
                    Err(reason) => self.log(now, Event::ReviewStopped { reason }),
                }
            }
            Ok(Decision::Complete { summary }) => match self.mission.complete() {
                Ok(()) => {
                    // The end of the mission is the one of its last step, but not of
                    // those that were not started.
                    let _ = self.change_sprint(now, |sprint| {
                        match sprint.current() == Some(sprint.steps().len() - 1) {
                            true => sprint.finish_step(),
                            false => sprint.stop(),
                        }
                    });
                    self.log(now, Event::Completed { summary });
                }
                Err(error) => self.brain_failed(now, &error),
            },
            Err(error) => self.brain_failed(now, &*error),
        }
    }

    /// Applies a decision of the round that started there. All that is not allowed ends it.
    fn step_round(&mut self, now: SystemTime, start: usize, decision: Result<Decision, BoxError>) {
        match decision {
            Ok(Decision::UseSkill { skill, input }) => {
                let known = self.infos.iter().position(|info| info.name == skill);
                let output = match known {
                    Some(index) if self.skills[index].is_read_only() => {
                        self.read_only(&skill, &input)
                    }
                    _ => Err("the human must ask for it".into()),
                };
                self.log(now, skill_event(skill, input, output));
            }
            Ok(Decision::SaveNote { title, text }) => self.write_note(now, title, text),
            Ok(Decision::DeleteNote { title }) => self.erase_note(now, title),
            Ok(Decision::Say { text, .. }) => {
                let channel = Channel::Private;
                self.log(now, Event::AgentSaid { text, channel });
                self.end_round(now, start);
            }
            // There will be another round: no need to insist.
            Err(error) => {
                let error = error.to_string();
                self.log(now, Event::BrainFailed { error });
                self.end_round(now, start);
            }
            Ok(_) => self.end_round(now, start),
        }
    }

    fn write_note(&mut self, now: SystemTime, title: String, text: String) {
        let event = match self.memory.save(now, Author::Agent, &title, &text) {
            Ok(()) => Event::NoteSaved { title, text },
            Err(error) => rejected(title, &error),
        };
        self.log(now, event);
    }

    fn erase_note(&mut self, now: SystemTime, title: String) {
        let event = match self.memory.delete(Author::Agent, &title) {
            Ok(()) => Event::NoteDeleted { title },
            Err(error) => rejected(title, &error),
        };
        self.log(now, event);
    }

    fn promise(
        &mut self,
        now: SystemTime,
        title: &str,
        start: SystemTime,
        due: SystemTime,
    ) -> Result<(), PromiseError> {
        let promise = Promise::new(now, title, start, due)?;
        let title = promise.title.clone();
        let mut open = self.promises().to_vec();
        match open.iter().position(|known| known.title == title) {
            Some(known) => open[known] = promise,
            None if open.len() >= MAX_PROMISES => return Err(PromiseError::TooMany),
            None => open.push(promise),
        }
        let change = PromiseChange::Made;
        self.log(
            now,
            Event::PromiseChanged {
                title,
                change,
                open,
            },
        );
        Ok(())
    }

    fn end_promise(
        &mut self,
        now: SystemTime,
        title: &str,
        is_kept: bool,
    ) -> Result<(), PromiseError> {
        let mut open = self.promises().to_vec();
        let known = open.iter().position(|known| known.title == title.trim());
        let title = open.remove(known.ok_or(PromiseError::Unknown)?).title;
        let change = match is_kept {
            true => PromiseChange::Kept,
            false => PromiseChange::Dropped,
        };
        self.log(
            now,
            Event::PromiseChanged {
                title,
                change,
                open,
            },
        );
        Ok(())
    }

    /// Reads what a reviewer needs.
    fn gather(&self, files: &[String]) -> Result<Material, String> {
        let (Some(reviews), Some(project)) = (&self.reviews, self.project()) else {
            return Err("nothing can be reviewed here".into());
        };
        let is_reading = |name: &str| {
            let mut skills = std::iter::zip(&self.skills, &self.infos);
            skills.any(|(skill, info)| info.name == name && skill.is_source())
        };
        let history = (reviews.history)(project);
        let source = |path: &str| (reviews.source)(project, path);
        Material::gather(files, &history, is_reading, &reviews.document, source)
    }

    /// Asks a reviewer for one decision about the files of the entry `start` and
    /// applies it.
    fn step_review(&mut self, now: SystemTime, start: usize) {
        let material = match (self.material.take(), &self.journal[start].event) {
            (Some(material), _) => Ok(material),
            // The program was restarted meanwhile.
            (None, Event::ReviewStarted { files }) => self.gather(files),
            (None, _) => Err("it has not started".into()),
        };
        let material = match material {
            Ok(material) => material,
            Err(reason) => return self.log(now, Event::ReviewStopped { reason }),
        };

        let since = self.journal[start..].iter().map(|entry| &entry.event);
        let failures = since
            .clone()
            .filter(|e| matches!(e, Event::BrainFailed { .. }));
        let failures = failures.count();
        let readings: Vec<_> = since
            .filter_map(|event| match event {
                Event::ReviewerRead {
                    skill,
                    input,
                    output,
                } => Some(Reading {
                    skill: skill.clone(),
                    input: input.clone(),
                    output: output.clone(),
                }),
                _ => None,
            })
            .collect();
        let can_read = readings.len() < MAX_READINGS;
        let skills: Vec<_> = std::iter::zip(&self.skills, &self.infos)
            .filter(|(skill, _)| can_read && skill.is_read_only() && skill.is_available())
            .map(|(_, info)| info.clone())
            .collect();

        let decision = self.brain.review(&Dossier {
            now,
            requests: &material.requests,
            documents: &material.documents,
            sources: &material.sources,
            readings: &readings,
            skills: &skills,
        });
        let event = match decision {
            Ok(ReviewDecision::Conclude {
                checks,
                mut findings,
            }) => {
                findings.truncate(MAX_FINDINGS);
                return self.log(now, Event::Reviewed { checks, findings });
            }
            Ok(ReviewDecision::Read { .. }) if !can_read => Event::ReviewStopped {
                reason: "the reviewer read too much without concluding".into(),
            },
            Ok(ReviewDecision::Read { skill, input }) => {
                let output = match skills.iter().any(|info| info.name == skill) {
                    true => self.read_only(&skill, &input),
                    false => Err("unknown skill".into()),
                };
                Event::ReviewerRead {
                    skill,
                    input,
                    output: output.unwrap_or_else(|error| format!("error: {error}")),
                }
            }
            Err(error) if failures + 1 >= MAX_REVIEW_FAILURES => Event::ReviewStopped {
                reason: error.to_string(),
            },
            Err(error) => {
                self.material = Some(material);
                return self.brain_failed(now, &*error);
            }
        };
        if matches!(event, Event::ReviewerRead { .. }) {
            self.material = Some(material);
        }
        self.log(now, event);
    }

    /// Runs a skill for a reviewer, which can't ask the human for anything.
    fn read_only(&mut self, name: &str, input: &str) -> Result<String, BoxError> {
        let index = self.infos.iter().position(|info| info.name == name);
        let index = index.ok_or("unknown skill")?;
        let skill = &mut self.skills[index];
        if self.infos[index].requires_approval && !skill.is_approved(input) {
            return Err("the human would have to approve it: do without it".into());
        }
        skill.run(input)
    }

    /// Logs what becomes of the running sprint.
    fn change_sprint(
        &mut self,
        now: SystemTime,
        change: impl FnOnce(&mut Sprint) -> Result<(), SprintError>,
    ) -> Result<(), SprintError> {
        let mut sprint = self.sprint().cloned().ok_or(SprintError::NotRunning)?;
        change(&mut sprint)?;
        self.log(now, Event::SprintChanged { sprint });
        Ok(())
    }

    /// Tells the skill that waits for an approval that it may not run.
    fn abandon(&mut self) {
        if let State::AwaitingApproval { skill, input } = &self.state
            && let Some(index) = self.infos.iter().position(|info| info.name == *skill)
        {
            self.skills[index].abandon(input);
        }
    }

    fn run_skill(&mut self, now: SystemTime, skill: String, input: String) {
        // The human may take long to approve.
        self.find_tools();
        let result = match self.infos.iter().position(|info| info.name == skill) {
            Some(index) => self.skills[index].run(&input),
            None => Err("unknown skill".into()),
        };

        self.log(now, skill_event(skill, input, result));
    }

    /// Retries later.
    fn brain_failed(&mut self, now: SystemTime, error: &dyn std::error::Error) {
        let error = error.to_string();
        self.log(now, Event::BrainFailed { error });
        self.sleep_exactly(now, now + self.limits.retry_delay);
    }

    /// Sleeps until the given time, or longer to respect `min_sleep`.
    fn sleep(&mut self, now: SystemTime, until: SystemTime) {
        let until = until.max(now + self.limits.min_sleep);
        let promise = self.next_promise(now);
        self.sleep_exactly(now, promise.map_or(until, |promise| until.min(promise)));
    }

    /// Waits for a message, or for the time of a promise.
    fn rest(&mut self, now: SystemTime) {
        self.log(now, Event::Idled);
        self.state = match self.next_promise(now) {
            Some(until) => State::Sleeping { until },
            None => State::Idle,
        };
    }

    /// When to wake up for a promise. It may be sooner than the agent can choose by itself:
    /// the human relies on it.
    fn next_promise(&self, now: SystemTime) -> Option<SystemTime> {
        let next = promise::next(self.promises(), now)?;
        Some(next.max(now + MIN_PROMISE_SLEEP.min(self.limits.min_sleep)))
    }

    fn sleep_exactly(&mut self, now: SystemTime, until: SystemTime) {
        self.log(now, Event::Slept { until });
        self.state = State::Sleeping { until };
    }

    fn log(&mut self, at: SystemTime, event: Event) {
        self.journal.push(Entry { at, event });
    }
}

/// Checks that a human can write this message.
///
/// # Errors
///
/// Returns [`EngineError::InvalidMessage`].
pub fn check_message(text: &str) -> Result<(), EngineError> {
    if text.trim().is_empty() || text.chars().count() > MAX_MESSAGE {
        return Err(EngineError::InvalidMessage);
    }
    Ok(())
}

/// Describes a skill.
fn info(skill: &dyn Skill) -> SkillInfo {
    SkillInfo {
        name: skill.name().to_owned(),
        description: skill.description().to_owned(),
        requires_approval: skill.requires_approval(),
    }
}

fn skill_event(skill: String, input: String, result: Result<String, BoxError>) -> Event {
    match result {
        Ok(output) => Event::SkillSucceeded {
            skill,
            input,
            output,
        },
        Err(error) => Event::SkillFailed {
            skill,
            input,
            error: error.to_string(),
        },
    }
}

fn rejected(title: String, error: &MemoryError) -> Event {
    Event::NoteRejected {
        title,
        error: error.to_string(),
    }
}
