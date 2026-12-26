//! Runs agents, without knowing how they are administered.

mod action;
mod budget;
mod computer;
mod idle;
mod images;
mod leaves;
mod missions;
mod models;
mod plugins;
mod projects;
mod rounds;
mod signals;
mod sites;
mod spending;
mod worker;
mod workspace;

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use engine::{
    BoxError, Brain, Channel, Colleague, ColleagueError, Engine, EngineError, Entry, Event, Limits,
    Memory, MemoryError, Mission, MissionError, MissionStatus, Reply, Skill, Snapshot, State,
    Watch,
};
use jiff::civil::Time;
use protocol::{Leave, Model, Setup, Update};
use skills::files::Workspace;
use skills::manage::ChangeError;
use store::{Expense, GeneralMessage, MissionOverview, Store, StoreError};
use thiserror::Error;
use tokio::sync::broadcast;
use uuid::Uuid;

use ::plugins::Problem;
pub use action::Action;
use computer::Computers;
use idle::Idle;
use missions::OwnMissions;
use plugins::Plugins;
use worker::{Order, Worker};

/// Messages of the general channel looked at to find what colleagues answered, and how many of
/// these answers each one is told, the latest ones.
const MAX_REPLIES_READ: usize = 100;
const MAX_REPLIES: usize = 10;

/// How to behave in a conversation, given to colleagues instead of a mission.
const CONVERSATION: &str = "a colleague of the human. Help them with what they ask";

/// Shortest sleep in a conversation, as each wake-up is billed by the LLM's
/// provider. Messages wake up the agent anyway.
const MIN_SLEEP: Duration = Duration::from_secs(15 * 60);

/// Told what each request to a model consumed.
pub type Meter = Box<dyn FnMut(Expense) + Send>;

/// Gives agents what they need to work.
pub trait AgentFactory: Send + Sync {
    /// Creates the brain of the agent in charge of a mission, relying on one of
    /// [`models`](Self::models), or the default one. It tells the meter what it consumes.
    ///
    /// # Errors
    ///
    /// Any failure. The mission is then not created.
    fn brain(&self, model: Option<&str>, meter: Meter) -> Result<Box<dyn Brain>, BoxError>;

    /// The models that brains can rely on. The human can choose none by default.
    fn models(&self) -> Vec<Model> {
        Vec::new()
    }

    /// Creates the skills of the agent in charge of a mission.
    fn skills(&self, mission: &Mission) -> Vec<Box<dyn Skill>>;

    /// Lets all agents, including those already at work, read these sites without
    /// asking, and no longer the previous ones.
    fn trust(&self, _sites: Vec<String>) {}

    /// What the server looks at, for agents to react to it.
    fn watches(&self) -> Vec<Arc<dyn Watch>> {
        Vec::new()
    }

    /// How long to wait before looking again.
    fn watch_pause(&self) -> Duration {
        Duration::from_secs(60)
    }

    /// The plugins that the human can use.
    fn plugins(&self) -> Vec<Arc<dyn ::plugins::Plugin>> {
        Vec::new()
    }

    /// The content of a file of the workspace of agents, for the human.
    ///
    /// # Errors
    ///
    /// Why it can't be read.
    fn file(&self, _path: &str) -> Result<Vec<u8>, BoxError> {
        Err("there is no workspace".into())
    }

    /// Asks one of [`models`](Self::models), or the default one, what an image of the workspace
    /// shows. It tells the meter what it consumes.
    ///
    /// # Errors
    ///
    /// Why the image can't be looked at, for the agent.
    fn look(
        &self,
        _model: Option<&str>,
        _meter: Meter,
        _path: &str,
        _question: &str,
    ) -> Result<String, BoxError> {
        Err("there is no workspace".into())
    }

    /// Where agents work, to keep there the folders of projects.
    fn workspace(&self) -> Option<Workspace> {
        None
    }

    /// Describes how agents are set up, to the human. Without a price, what they
    /// spend can't be limited.
    fn setup(&self) -> Setup {
        Setup::default()
    }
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
    /// No project has this id.
    #[error("project {0} does not exist")]
    UnknownProject(Uuid),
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
    /// The leave would already be over.
    #[error("a colleague can't be back from leave before tomorrow")]
    InvalidLeave,
    /// This number of days can't be used.
    #[error("colleagues go on leave after 1 to {} days", protocol::MAX_IDLE_DAYS)]
    InvalidIdleDays,
    /// This percentage can't be used.
    #[error("the human is alerted from 1 to 99 % of the budget")]
    InvalidBudget,
    /// These commands can't be forbidden.
    #[error("commands are words, without a star except at the end, and there are 200 at most")]
    InvalidBlockedCommands,
    /// No agent waits for the result of this command.
    #[error("nobody waits for this command")]
    UnknownCommand,
    /// This model can't be chosen.
    #[error("model {0:?} is not available")]
    UnknownModel(String),
    /// A limit would have no effect.
    #[error("spending can't be limited: the price of the model is not known")]
    UnknownPrice,
    /// This file does not exist, or can't be read.
    #[error("can't read this file: {0}")]
    UnknownFile(#[source] BoxError),
    /// This folder does not exist, or can't be read.
    #[error("can't read this folder: {0}")]
    UnknownFolder(#[source] BoxError),
    /// The human can't change this file or this folder.
    #[error("can't change this file: {0}")]
    Change(#[from] ChangeError),
    /// The folder of a project can't be deleted.
    #[error("can't delete the files of the project: {0}")]
    Folder(#[source] BoxError),
    /// This is not the domain of a site.
    #[error("invalid site: {0}")]
    InvalidSite(#[source] BoxError),
    /// No plugin has this id, nor any account.
    #[error("unknown plugin {0:?}")]
    UnknownPlugin(String),
    /// The settings of a plugin can't be used.
    #[error("invalid settings, {0}")]
    InvalidSettings(String),
    /// An account of a plugin can't have this name, or this plugin has only one.
    #[error("invalid account, {0}")]
    InvalidAccount(&'static str),
    /// A plugin does not work. This is written for the human.
    #[error("{0}")]
    Plugin(Problem),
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
    /// Whether it waits because its colleague is on leave.
    pub away: bool,
}

impl MissionView {
    /// Identifies what the agent is waiting for, if it waits for a human: the
    /// position in the journal of the request.
    pub fn pending_request(&self) -> Option<usize> {
        self.overview.pending_request
    }
}

/// A colleague, as seen from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColleagueView {
    /// What is stored.
    pub colleague: Colleague,
    /// The mission that never ends where the human writes to it.
    pub conversation: MissionView,
    /// When it looks by itself at what could help the human, if so.
    pub round: Option<Time>,
    /// While it does nothing, if it is on leave.
    pub leave: Option<Leave>,
    /// The model that it usually relies on, if it is not the one of the server.
    pub model: Option<String>,
    /// How many of its messages there are unread.
    pub unread: usize,
}

/// How many updates a slow subscriber can be late, before it misses some.
const MAX_LATE_UPDATES: usize = 256;

/// Runs an agent per mission, each in its own thread, and saves them.
///
/// Its methods block, for as long as a decision of the brain for
/// [`act`](Self::act): don't call them from asynchronous code directly.
pub struct Supervisor {
    /// Given to the skills that act on missions.
    itself: Weak<Self>,
    store: Arc<Mutex<Store>>,
    factory: Arc<dyn AgentFactory>,
    workers: Arc<Mutex<HashMap<Uuid, Worker>>>,
    plugins: Plugins,
    /// Held while missions are given to colleagues or these deleted, so that no
    /// mission is given to a deleted one.
    assigning: Mutex<()>,
    /// Dropped to stop looking at what happens outside.
    watching: Mutex<Option<Sender<()>>>,
    /// Whether the human is still there.
    idle: Arc<Idle>,
    /// Where commands can be run.
    computers: Computers,
    /// `None` once stopped, to end subscriptions.
    updates: Mutex<Option<broadcast::Sender<Update>>>,
}

impl Supervisor {
    /// Resumes all the stored missions that are not over, and starts a
    /// conversation with the colleagues that have none.
    ///
    /// The store must not be used by another supervisor.
    ///
    /// # Errors
    ///
    /// Any error from the store or the factory.
    pub fn start(
        store: Store,
        factory: impl AgentFactory + 'static,
    ) -> Result<Arc<Self>, SupervisorError> {
        let idle = Arc::new(Idle::read(&store)?);
        let supervisor = Arc::new_cyclic(|itself| Self {
            itself: itself.clone(),
            store: Arc::new(Mutex::new(store)),
            plugins: Plugins::new(factory.plugins()),
            factory: Arc::new(factory),
            workers: Arc::default(),
            assigning: Mutex::default(),
            watching: Mutex::default(),
            idle,
            computers: Computers::default(),
            updates: Mutex::new(Some(broadcast::Sender::new(MAX_LATE_UPDATES))),
        });

        supervisor.apply_sites()?;
        let mut engines = Vec::new();
        // Not in the loop's header, which would keep the store locked.
        let missions = supervisor.store().missions()?;
        for overview in missions {
            if overview.mission.status().is_terminal() {
                continue;
            }
            // Not in the condition either: creating the engine reads the store.
            let snapshot = supervisor.store().load(overview.mission.id())?;
            if let Some(snapshot) = snapshot {
                engines.push(supervisor.engine(snapshot, overview.model.as_deref())?);
            }
        }
        // Only once everything is known to be valid. Plugins first, not to miss
        // what agents say.
        supervisor.start_plugins()?;
        for engine in engines {
            supervisor.spawn(engine);
        }

        // Created by a version without conversations, or just before a crash.
        let known: Vec<_> = supervisor.colleagues()?;
        let colleagues = supervisor.store().colleagues()?;
        for colleague in colleagues {
            if !known.iter().any(|view| view.colleague == colleague) {
                supervisor.start_conversation(&colleague)?;
            }
        }
        let watching = supervisor.watch();
        *lock(&supervisor.watching) = Some(watching);
        Ok(supervisor)
    }

    /// Subscribes to what changes from now on. It ends when the supervisor
    /// [stops](Self::stop). `None` if it already did.
    pub fn subscribe(&self) -> Option<broadcast::Receiver<Update>> {
        lock(&self.updates)
            .as_ref()
            .map(broadcast::Sender::subscribe)
    }

    /// The content of a file that agents made or were given.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownFile`].
    pub fn file(&self, path: &str) -> Result<Vec<u8>, SupervisorError> {
        self.factory
            .file(path)
            .map_err(SupervisorError::UnknownFile)
    }

    fn publish(&self, update: Update) {
        if let Some(updates) = &*lock(&self.updates) {
            // It fails when nobody listens.
            let _ = updates.send(update);
        }
    }

    /// Adds a colleague and starts a conversation with it. It does nothing until
    /// one writes to it.
    ///
    /// # Errors
    ///
    /// Any [`SupervisorError`].
    pub fn create_colleague(
        &self,
        name: &str,
        instructions: &str,
        model: Option<&str>,
    ) -> Result<ColleagueView, SupervisorError> {
        let colleague = Colleague::new(name)?.with_instructions(instructions)?;
        self.check_model(model)?;
        self.check_price_for_all(model)?;
        self.store().save_colleague(&colleague)?;
        self.store().save_model(colleague.id(), model)?;
        let conversation = self.start_conversation(&colleague)?;
        Ok(ColleagueView {
            colleague,
            conversation,
            round: None,
            leave: None,
            model: model.map(str::to_owned),
            unread: 0,
        })
    }

    /// Replaces the instructions of a colleague: its role and how to behave, in its
    /// conversation and all its missions. It follows them from its next decision,
    /// without being woken up.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownColleague`], [`SupervisorError::Colleague`] or
    /// [`SupervisorError::Store`].
    pub fn instruct(&self, id: Uuid, instructions: &str) -> Result<ColleagueView, SupervisorError> {
        let _assigning = lock(&self.assigning);
        let colleague = self.find_colleague(id)?.with_instructions(instructions)?;
        self.store().save_colleague(&colleague)?;

        let mut missions = self.store().missions()?;
        missions.retain(|overview| overview.mission.colleague_id() == Some(id));
        for overview in missions {
            if let Some(worker) = self.workers().get(&overview.mission.id()) {
                // No need to wait: orders are followed one after the other. An agent
                // that stopped will read them when it restarts.
                drop(worker.handle().send(Order::Introduce(colleague.clone())));
            }
        }
        self.publish(Update::Everything);
        self.colleague(id)
    }

    fn colleague(&self, id: Uuid) -> Result<ColleagueView, SupervisorError> {
        let mut colleagues = self.colleagues()?.into_iter();
        colleagues
            .find(|view| view.colleague.id() == id)
            .ok_or(SupervisorError::UnknownColleague(id))
    }

    /// Deletes a colleague and its conversation, including what it wrote in the
    /// general channel. Its missions are kept, without any colleague.
    ///
    /// If it is busy, this waits for the end of its current steps.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownColleague`] or [`SupervisorError::Store`].
    pub fn delete_colleague(&self, id: Uuid) -> Result<(), SupervisorError> {
        let _assigning = lock(&self.assigning);
        self.find_colleague(id)?;
        let mut missions = self.store().missions()?;
        missions.retain(|overview| overview.mission.colleague_id() == Some(id));

        // Agents must not save their mission with a colleague that is deleted.
        // All are asked before waiting for any.
        let mut unassigned = Vec::new();
        let mut stopping = Vec::new();
        for overview in &missions {
            let mission_id = overview.mission.id();
            if overview.mission.is_conversation() {
                let worker = self.workers().remove(&mission_id);
                stopping.extend(worker.map(Worker::stop));
            } else if let Some(worker) = self.workers().get(&mission_id) {
                unassigned.push(worker.handle().send(Order::Assign {
                    colleague: None,
                    brain: None,
                    skills: Vec::new(),
                }));
            }
        }
        for result in unassigned {
            // Fails if the mission is over or its agent stopped: the store does
            // what is left.
            let _ = result.recv();
        }
        for thread in stopping {
            // An agent that panicked doesn't save anything either.
            let _ = thread.join();
        }

        self.store().delete_colleague(id)?;
        self.plugins.forget_colleague(id);
        self.publish(Update::Everything);
        Ok(())
    }

    fn find_colleague(&self, id: Uuid) -> Result<Colleague, SupervisorError> {
        let mut colleagues = self.store().colleagues()?.into_iter();
        colleagues
            .find(|colleague| colleague.id() == id)
            .ok_or(SupervisorError::UnknownColleague(id))
    }

    fn start_conversation(&self, colleague: &Colleague) -> Result<MissionView, SupervisorError> {
        let objective = format!("You are {}, {CONVERSATION}.", colleague.name());
        let mission = Mission::conversation(colleague.id(), objective)?;
        self.add(Snapshot::new(mission, State::Idle, Vec::new()), None)
    }

    /// All colleagues, oldest first.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Store`].
    pub fn colleagues(&self) -> Result<Vec<ColleagueView>, SupervisorError> {
        let colleagues = self.store().colleagues()?;
        let mut conversations = self.store().missions()?;
        conversations.retain(|overview| overview.mission.is_conversation());
        let unread = self.store().unread()?;
        let rounds = self.store().rounds()?;
        let leaves = self.store().leaves()?;
        let mut models = self.store().models()?;

        let views = colleagues.into_iter().filter_map(move |colleague| {
            let index = conversations
                .iter()
                // One that is being created may have none yet.
                .position(|overview| overview.mission.colleague_id() == Some(colleague.id()))?;
            Some(ColleagueView {
                model: models.remove(&colleague.id()),
                round: rounds.get(&colleague.id()).map(|it| rounds::time(it.at)),
                leave: leaves.get(&colleague.id()).and_then(leaves::current),
                unread: unread.get(&Some(colleague.id())).copied().unwrap_or(0),
                colleague,
                conversation: self.view(conversations.swap_remove(index)),
            })
        });
        Ok(views.collect())
    }

    /// The names of those who get what is written to all in the general channel, except
    /// this one.
    fn others(&self, colleague: Uuid) -> Vec<String> {
        let recipients = self.recipients("").unwrap_or_else(|error| {
            tracing::error!(%error, "can't read who the other colleagues are");
            Vec::new()
        });
        recipients
            .into_iter()
            .filter(|view| view.colleague.id() != colleague)
            .map(|view| view.colleague.name().to_owned())
            .collect()
    }

    /// What the others answered to a message of the general channel, that this one got at
    /// `heard`. It ends when the human writes there again.
    fn replies(&self, colleague: Uuid, heard: SystemTime, text: &str) -> Vec<Reply> {
        let read = || -> Result<Vec<Reply>, SupervisorError> {
            let messages = self.store().general(MAX_REPLIES_READ)?;
            // It is saved before anyone gets it, which may take a while.
            let is_it =
                |it: &GeneralMessage| it.author.is_none() && it.text == text && it.at <= heard;
            let Some(start) = messages.iter().rposition(is_it) else {
                return Ok(Vec::new());
            };
            let mut names = HashMap::new();
            for view in self.colleagues()? {
                names.insert(view.colleague.id(), view.colleague.name().to_owned());
            }
            let replies = messages.into_iter().skip(start + 1).map_while(|message| {
                let author = message.author?;
                Some((author, message.at, message.text))
            });
            let replies = replies.filter(|(author, ..)| *author != colleague);
            let replies = replies.filter_map(|(author, at, text)| {
                let author = names.get(&author)?.clone();
                Some(Reply { at, author, text })
            });
            let mut replies: Vec<_> = replies.collect();
            replies.drain(..replies.len().saturating_sub(MAX_REPLIES));
            Ok(replies)
        };
        read().unwrap_or_else(|error| {
            tracing::error!(%error, "can't read what other colleagues answered");
            Vec::new()
        })
    }

    /// Those who should get a message of the general channel.
    fn recipients(&self, text: &str) -> Result<Vec<ColleagueView>, SupervisorError> {
        let mut colleagues = self.colleagues()?;
        let is_named = |view: &ColleagueView| protocol::mentions(text, view.colleague.name());
        if colleagues.iter().any(is_named) {
            colleagues.retain(is_named);
        }
        colleagues.retain(|view| {
            let mission = &view.conversation.overview.mission;
            mission.status() == MissionStatus::Active && !view.conversation.away
        });
        Ok(colleagues)
    }

    /// Writes to all colleagues, or only to those that are named, such as
    /// `@Ada`. Returns the message and the ids of those who got it: neither the
    /// paused ones, nor those on leave or stopped by an error.
    ///
    /// If some are busy, this waits for the end of their current step.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Engine`] if the message is invalid, or
    /// [`SupervisorError::Store`].
    pub fn announce(&self, text: &str) -> Result<(GeneralMessage, Vec<Uuid>), SupervisorError> {
        engine::check_message(text)?;
        self.call_everyone_back();
        let colleagues = self.recipients(text)?;

        let at = SystemTime::now();
        self.store().save_announcement(at, text)?;
        self.publish(Update::General);

        // Sent to all before waiting for any.
        let sent: Vec<_> = colleagues
            .iter()
            .filter_map(|view| {
                let id = view.conversation.overview.mission.id();
                let result = self.workers().get(&id)?.handle().send(Action::Say {
                    text: text.into(),
                    channel: Channel::General,
                });
                Some((view.colleague.id(), result))
            })
            .collect();
        let recipients = sent
            .into_iter()
            .filter(|(_, result)| matches!(result.recv(), Ok(Ok(()))))
            .map(|(id, _)| id)
            .collect();

        let message = GeneralMessage {
            at,
            author: None,
            text: text.into(),
        };
        Ok((message, recipients))
    }

    /// How many messages of the general channel are unread.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Store`].
    pub fn general_unread(&self) -> Result<usize, SupervisorError> {
        Ok(self.store().unread()?.get(&None).copied().unwrap_or(0))
    }

    /// Remembers that the general channel is read until this time.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Store`].
    pub fn mark_general_read(&self, until: SystemTime) -> Result<usize, SupervisorError> {
        // What is yet to come can't be read.
        self.store().mark_read(None, until.min(SystemTime::now()))?;
        self.publish(Update::General);
        self.general_unread()
    }

    /// Remembers that the conversation with a colleague is read until this time.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownColleague`] or [`SupervisorError::Store`].
    pub fn mark_read(
        &self,
        colleague: Uuid,
        until: SystemTime,
    ) -> Result<ColleagueView, SupervisorError> {
        let until = until.min(SystemTime::now());
        self.store().mark_read(Some(colleague), until)?;
        let view = self.colleague(colleague)?;
        self.publish(Update::Mission {
            id: view.conversation.overview.mission.id(),
        });
        Ok(view)
    }

    /// The last `limit` messages of the general channel, oldest first.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Store`].
    pub fn general(&self, limit: usize) -> Result<Vec<GeneralMessage>, SupervisorError> {
        Ok(self.store().general(limit)?)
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
        model: Option<&str>,
    ) -> Result<MissionView, SupervisorError> {
        let _assigning = lock(&self.assigning);
        self.find_colleague(colleague_id)?;
        self.check_model(model)?;
        let mission = Mission::new(colleague_id, objective)?;
        let actual = self.model_of(&mission, model)?;
        self.check_price(colleague_id, actual.as_deref())?;
        self.add(Snapshot::new(mission, State::Ready, Vec::new()), model)
    }

    /// Gives a mission to a colleague, or to nobody: it then waits for one. Its
    /// journal and notes are kept, but not a request for approval.
    ///
    /// If the agent is busy, this waits for the end of its current step.
    ///
    /// # Errors
    ///
    /// Any [`SupervisorError`], notably if this is a conversation.
    pub fn assign(
        &self,
        id: Uuid,
        colleague: Option<Uuid>,
    ) -> Result<MissionView, SupervisorError> {
        let _assigning = lock(&self.assigning);
        let colleague = colleague.map(|id| self.find_colleague(id)).transpose()?;
        let MissionOverview {
            mut mission, model, ..
        } = self.mission(id)?.overview;
        if mission.status().is_terminal() {
            return Err(SupervisorError::MissionOver(mission.status()));
        }
        mission.assign(colleague.as_ref().map(Colleague::id))?;
        let mut brain = None;
        if let Some(colleague) = &colleague {
            let actual = self.model_of(&mission, model.as_deref())?;
            self.check_price(colleague.id(), actual.as_deref())?;
            brain = Some(self.brain(&mission, model.as_deref())?);
        }
        let skills = self.skills(&mission);
        self.order(
            id,
            Order::Assign {
                colleague,
                brain,
                skills,
            },
        )
    }

    /// Saves a new mission and starts its agent. `model` is its own one, if any.
    fn add(&self, snapshot: Snapshot, model: Option<&str>) -> Result<MissionView, SupervisorError> {
        let id = snapshot.mission().id();
        let engine = self.engine(snapshot.clone(), model)?;
        self.store().save(&snapshot)?;
        self.store().save_mission_model(id, model)?;
        self.spawn(engine);
        self.publish(Update::Everything);
        self.mission(id)
    }

    /// All missions, oldest first, without the conversations: see
    /// [`colleagues`](Self::colleagues).
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Store`].
    pub fn missions(&self) -> Result<Vec<MissionView>, SupervisorError> {
        let mut missions = self.all_missions()?;
        missions.retain(|view| !view.overview.mission.is_conversation());
        Ok(missions)
    }

    /// With the conversations.
    pub(crate) fn all_missions(&self) -> Result<Vec<MissionView>, SupervisorError> {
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
        self.order(id, action)
    }

    fn order(&self, id: Uuid, order: impl Into<Order>) -> Result<MissionView, SupervisorError> {
        // The lock must not be held while waiting for the agent.
        let handle = self.workers().get(&id).map(Worker::handle);

        match handle.and_then(|handle| handle.perform(order)) {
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
        lock(&self.watching).take();
        self.plugins.stop();
        // Agents have the other senders.
        lock(&self.updates).take();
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

    /// The skills that depend on neither the mission nor the state of the agent.
    fn skills(&self, mission: &Mission) -> Vec<Box<dyn Skill>> {
        let mut skills = self.factory.skills(mission);
        if let Some(workspace) = self.factory.workspace() {
            if let Some(id) = mission.colleague_id()
                && let Ok(colleague) = self.find_colleague(id)
            {
                workspace.introduce(id, colleague.name());
            }
            skills.push(Box::new(images::LookAtImage {
                supervisor: self.itself.clone(),
                mission: mission.id(),
            }));
        }
        if let Some(colleague) = mission.colleague_id() {
            skills.extend(self.notify_skill(colleague));
        }
        skills
    }

    fn engine(&self, snapshot: Snapshot, model: Option<&str>) -> Result<Engine, SupervisorError> {
        let mission_id = snapshot.mission().id();
        let brain = self.brain(snapshot.mission(), model)?;
        let mut skills = self.skills(snapshot.mission());
        let is_conversation = snapshot.mission().is_conversation();
        let colleague = match snapshot.mission().colleague_id() {
            Some(id) => Some(self.find_colleague(id)?),
            None => None,
        };
        let store = Arc::clone(&self.store);
        let itself = self.itself.clone();
        let owner = self.itself.clone();
        let mut engine = Engine::restore(snapshot, brain)
            .with_signals(move |colleague| {
                let supervisor = itself.upgrade();
                supervisor.map_or_else(Vec::new, |s| s.signals(colleague))
            })
            .with_tools(move |colleague| {
                let supervisor = owner.upgrade();
                supervisor.map_or_else(Vec::new, |s| {
                    let mut skills = s.plugin_skills(colleague);
                    // First, not to be replaced by a tool with the same name.
                    skills.insert(0, s.computer_skill(mission_id));
                    skills
                })
            })
            .with_budget(move |colleague, now| spending::budget(&store, colleague, now));
        engine = self.with_projects(engine);
        if let Some(colleague) = colleague {
            engine.introduce(colleague);
        }
        if is_conversation && let Some(colleague) = engine.mission().colleague_id() {
            let missions = OwnMissions {
                colleague,
                conversation: engine.mission().id(),
                supervisor: self.itself.clone(),
            };
            skills.extend(missions.skills());
            let others = self.itself.clone();
            let replies = self.itself.clone();
            engine = engine
                .with_missions(move || missions.list())
                .with_others(move || {
                    let supervisor = others.upgrade();
                    supervisor.map_or_else(Vec::new, |s| s.others(colleague))
                })
                .with_replies(move |heard, text| {
                    let supervisor = replies.upgrade();
                    supervisor.map_or_else(Vec::new, |s| s.replies(colleague, heard, text))
                })
                .with_limits(Limits {
                    min_sleep: MIN_SLEEP,
                    ..Limits::default()
                });
        } else {
            let store = Arc::clone(&self.store);
            engine = engine.with_shared_memory(move |colleague| {
                lock(&store)
                    .colleague_notes(colleague)
                    .unwrap_or_else(|error| {
                        tracing::error!(%error, "can't read what a colleague knows");
                        Memory::default()
                    })
            });
        }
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
        let workers = Arc::downgrade(&self.workers);
        let updates = lock(&self.updates).clone();
        let mut known = engine.journal().len();
        let mut project = engine.project();
        let workspace = self.factory.workspace();
        let save = move |engine: &Engine| {
            lock(&store).save(&engine.snapshot())?;

            let new = &engine.journal()[known..];
            known = engine.journal().len();
            if let (Some(workspace), Some(project)) = (&workspace, engine.project()) {
                projects::fill_folder(&store, workspace, project, new);
            }
            let mission = engine.mission();
            if !mission.is_conversation() {
                let reports: Vec<_> = new
                    .iter()
                    .filter_map(|entry| missions::report(&entry.event))
                    .collect();
                if !reports.is_empty() {
                    missions::send_reports(mission, reports, &store, &workers);
                }
            }
            if let Some(updates) = &updates {
                // They fail when nobody listens.
                let _ = updates.send(Update::Mission { id });
                // The one it leaves may have changed too.
                let previous = std::mem::replace(&mut project, engine.project());
                let left = previous.filter(|previous| project != Some(*previous));
                if !new.is_empty() {
                    for id in left.into_iter().chain(project) {
                        let _ = updates.send(Update::Project { id });
                    }
                }
                if new.iter().any(is_general) {
                    let _ = updates.send(Update::General);
                }
            }
            Ok(())
        };
        let (store, idle) = (Arc::clone(&self.store), Arc::clone(&self.idle));
        let is_away = move |engine: &Engine| {
            let colleague = engine.mission().colleague_id();
            idle.is_everyone_away()
                || colleague.is_some_and(|id| leaves::is_away(&lock(&store), id))
        };
        let worker = Worker::spawn(engine, save, is_away);

        let mut workers = self.workers();
        workers.retain(|_, worker| worker.is_running());
        workers.insert(id, worker);
    }

    fn view(&self, overview: MissionOverview) -> MissionView {
        let id = overview.mission.id();
        let is_over = overview.mission.status().is_terminal();
        let running = !is_over && self.workers().get(&id).is_some_and(Worker::is_running);
        let colleague = overview.mission.colleague_id().filter(|_| !is_over);
        let away = colleague
            .is_some_and(|id| self.is_everyone_away() || leaves::is_away(&self.store(), id));
        MissionView {
            overview,
            running,
            away,
        }
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }

    fn workers(&self) -> MutexGuard<'_, HashMap<Uuid, Worker>> {
        lock(&self.workers)
    }
}

/// Whether an agent wrote in the general channel.
fn is_general(entry: &Entry) -> bool {
    matches!(
        entry.event,
        Event::AgentSaid {
            channel: Channel::General,
            ..
        }
    )
}

/// Locks even if another thread panicked: a transaction it left is cancelled.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
