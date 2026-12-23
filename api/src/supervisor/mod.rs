//! Runs agents, without knowing how they are administered.

mod action;
mod worker;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use engine::{
    BoxError, Brain, Colleague, ColleagueError, Engine, EngineError, Entry, Memory, MemoryError,
    Mission, MissionError, MissionStatus, Skill, Snapshot, State,
};
use store::{MissionOverview, Store, StoreError};
use thiserror::Error;
use uuid::Uuid;

pub use action::Action;
use worker::Worker;

/// Gives agents what they need to work. Called once per mission.
pub trait AgentFactory: Send + Sync {
    /// Creates the brain of an agent.
    ///
    /// # Errors
    ///
    /// Any failure. The mission is then not created.
    fn brain(&self) -> Result<Box<dyn Brain>, BoxError>;

    /// Creates the skills of the agent in charge of a mission.
    fn skills(&self, mission: &Mission) -> Vec<Box<dyn Skill>>;
}

/// Errors returned by a [`Supervisor`].
#[derive(Debug, Error)]
pub enum SupervisorError {
    /// No colleague has this id.
    #[error("colleague {0} does not exist")]
    UnknownColleague(Uuid),
    /// No mission has this id.
    #[error("mission {0} does not exist")]
    UnknownMission(Uuid),
    /// The colleague is invalid.
    #[error(transparent)]
    Colleague(#[from] ColleagueError),
    /// The mission is invalid, or can't change this way.
    #[error(transparent)]
    Mission(#[from] MissionError),
    /// The agent is not waiting for this.
    #[error(transparent)]
    Engine(#[from] EngineError),
    /// The note is invalid, or can't be changed.
    #[error(transparent)]
    Memory(#[from] MemoryError),
    /// The agent is now waiting for something else than what was replied to.
    #[error("request {0} is not the one the agent is waiting for")]
    OutdatedRequest(usize),
    /// The mission is over: nothing can be done anymore.
    #[error("the mission is {0}")]
    MissionOver(MissionStatus),
    /// The agent stopped because of an error, see the logs. Restarting the
    /// program resumes it.
    #[error("the agent has stopped because of an error")]
    AgentStopped,
    /// Any error from the database.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The brain or the skills could not be created.
    #[error("can't create the agent: {0}")]
    Factory(#[source] BoxError),
}

/// A mission, as seen from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionView {
    /// What is stored.
    pub overview: MissionOverview,
    /// Whether an agent is in charge of the mission. `false` once it is over, or
    /// if the agent stopped because of an error.
    pub running: bool,
}

impl MissionView {
    /// Identifies what the agent is waiting for, if it waits for a human: the
    /// position in the journal of the request.
    pub fn pending_request(&self) -> Option<usize> {
        pending_request(&self.overview.state, self.overview.journal_len)
    }
}

/// A request is always the last entry, as nothing happens until it is replied to.
fn pending_request(state: &State, journal_len: usize) -> Option<usize> {
    match state {
        State::AwaitingApproval { .. } | State::AwaitingAnswer { .. } => journal_len.checked_sub(1),
        _ => None,
    }
}

/// Runs an agent per mission, each in its own thread, and saves them.
///
/// Its methods block, for as long as a decision of the brain for
/// [`act`](Self::act): don't call them from asynchronous code directly.
pub struct Supervisor {
    store: Arc<Mutex<Store>>,
    factory: Box<dyn AgentFactory>,
    workers: Mutex<HashMap<Uuid, Worker>>,
}

impl Supervisor {
    /// Resumes all the stored missions that are not over.
    ///
    /// The store must not be used by another supervisor.
    ///
    /// # Errors
    ///
    /// Any error from the store or the factory.
    pub fn start(
        store: Store,
        factory: impl AgentFactory + 'static,
    ) -> Result<Self, SupervisorError> {
        let supervisor = Self {
            store: Arc::new(Mutex::new(store)),
            factory: Box::new(factory),
            workers: Mutex::default(),
        };

        let mut engines = Vec::new();
        // Not in the loop's header, which would keep the store locked.
        let missions = supervisor.store().missions()?;
        for overview in missions {
            if overview.mission.status().is_terminal() {
                continue;
            }
            if let Some(snapshot) = supervisor.store().load(overview.mission.id())? {
                engines.push(supervisor.engine(snapshot)?);
            }
        }
        // Only once everything is known to be valid.
        for engine in engines {
            supervisor.spawn(engine);
        }
        Ok(supervisor)
    }

    /// Adds a colleague.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Colleague`] or [`SupervisorError::Store`].
    pub fn create_colleague(&self, name: &str) -> Result<Colleague, SupervisorError> {
        let colleague = Colleague::new(name)?;
        self.store().save_colleague(&colleague)?;
        Ok(colleague)
    }

    /// All colleagues, oldest first.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Store`].
    pub fn colleagues(&self) -> Result<Vec<Colleague>, SupervisorError> {
        Ok(self.store().colleagues()?)
    }

    /// Adds a mission, as a draft: its agent does nothing until it is
    /// [submitted](Action::Submit) and [activated](Action::Activate).
    ///
    /// # Errors
    ///
    /// Any [`SupervisorError`].
    pub fn create_mission(
        &self,
        colleague_id: Uuid,
        objective: &str,
    ) -> Result<MissionView, SupervisorError> {
        if !self.colleagues()?.iter().any(|c| c.id() == colleague_id) {
            return Err(SupervisorError::UnknownColleague(colleague_id));
        }

        let mission = Mission::new(colleague_id, objective)?;
        let id = mission.id();
        let snapshot = Snapshot::new(mission, State::Ready, Vec::new());
        let engine = self.engine(snapshot.clone())?;
        self.store().save(&snapshot)?;
        self.spawn(engine);
        self.mission(id)
    }

    /// All missions, oldest first.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Store`].
    pub fn missions(&self) -> Result<Vec<MissionView>, SupervisorError> {
        let missions = self.store().missions()?;
        Ok(missions.into_iter().map(|m| self.view(m)).collect())
    }

    /// A single mission.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownMission`] or [`SupervisorError::Store`].
    pub fn mission(&self, id: Uuid) -> Result<MissionView, SupervisorError> {
        let overview = self.store().mission(id)?;
        overview
            .map(|overview| self.view(overview))
            .ok_or(SupervisorError::UnknownMission(id))
    }

    /// Reads up to `limit` entries of a journal, from the position `from`.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownMission`] or [`SupervisorError::Store`].
    pub fn journal(
        &self,
        id: Uuid,
        from: usize,
        limit: usize,
    ) -> Result<Vec<Entry>, SupervisorError> {
        self.mission(id)?;
        Ok(self.store().journal(id, from, limit)?)
    }

    /// The notes of a mission.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownMission`] or [`SupervisorError::Store`].
    pub fn notes(&self, id: Uuid) -> Result<Memory, SupervisorError> {
        self.mission(id)?;
        Ok(self.store().notes(id)?)
    }

    /// Acts on a mission, and returns it once this is done and saved.
    ///
    /// If the agent is busy, this waits for the end of its current step.
    ///
    /// # Errors
    ///
    /// Any [`SupervisorError`].
    pub fn act(&self, id: Uuid, action: Action) -> Result<MissionView, SupervisorError> {
        // The lock must not be held while waiting for the agent.
        let handle = self.workers().get(&id).map(Worker::handle);

        match handle.and_then(|handle| handle.perform(action)) {
            Some(result) => {
                result?;
                self.mission(id)
            }
            None => match self.mission(id)?.overview.mission.status() {
                status if status.is_terminal() => Err(SupervisorError::MissionOver(status)),
                _ => Err(SupervisorError::AgentStopped),
            },
        }
    }

    /// Stops all agents, waiting up to `timeout` for the end of their current
    /// step. Returns whether they all stopped in time.
    pub fn stop(&self, timeout: Duration) -> bool {
        let threads: Vec<_> = self
            .workers()
            .drain()
            .map(|(_, worker)| worker.stop())
            .collect();

        let deadline = Instant::now() + timeout;
        while !threads.iter().all(|thread| thread.is_finished()) {
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
        true
    }

    fn engine(&self, snapshot: Snapshot) -> Result<Engine, SupervisorError> {
        let brain = self.factory.brain().map_err(SupervisorError::Factory)?;
        let skills = self.factory.skills(snapshot.mission());
        let mut engine = Engine::restore(snapshot, brain);
        for skill in skills {
            engine = engine
                .with_skill(skill)
                .map_err(|error| SupervisorError::Factory(error.into()))?;
        }
        Ok(engine)
    }

    fn spawn(&self, engine: Engine) {
        let id = engine.mission().id();
        let store = Arc::clone(&self.store);
        let worker = Worker::spawn(engine, move |engine| lock(&store).save(&engine.snapshot()));

        let mut workers = self.workers();
        workers.retain(|_, worker| worker.is_running());
        workers.insert(id, worker);
    }

    fn view(&self, overview: MissionOverview) -> MissionView {
        let id = overview.mission.id();
        let running = !overview.mission.status().is_terminal()
            && self.workers().get(&id).is_some_and(Worker::is_running);
        MissionView { overview, running }
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }

    fn workers(&self) -> MutexGuard<'_, HashMap<Uuid, Worker>> {
        lock(&self.workers)
    }
}

/// Locks even if another thread panicked: a transaction it left is cancelled.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
