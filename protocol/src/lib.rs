//! What is exchanged with the API, shared by the server and its clients so that
//! they can't disagree.
//!
//! These types are kept apart from those of the engine, which can so change
//! without breaking clients.

mod commands;
mod fields;

use std::collections::BTreeMap;
use std::fmt;

use jiff::Timestamp;
use jiff::civil::{Date, Time};
use serde::{Deserialize, Serialize};
#[cfg(feature = "openapi")]
use utoipa::ToSchema;
use uuid::Uuid;

pub use commands::{
    BLOCKED_COMMANDS, MAX_BLOCKED, MAX_COMMAND, RUN_ON_COMPUTER, blocked, blocked_commands,
    unreadable,
};
pub use fields::{Field, fields};

/// An agent, to which one writes and gives missions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Colleague {
    pub id: Uuid,
    #[cfg_attr(feature = "openapi", schema(example = "Ada"))]
    pub name: String,
    /// Its role and how to behave, in this conversation and all its missions.
    /// Empty if nothing was said.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "You are our accountant. Be formal.")
    )]
    pub instructions: String,
    /// When it makes its daily round, see [`Round`]. Null if it makes none.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>, example = "09:00:00"))]
    pub round: Option<Time>,
    /// Null unless it is on leave.
    #[serde(default)]
    pub leave: Option<Leave>,
    /// The id of the [`Model`] that it usually relies on. Null for the one of the server.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = "openai/gpt-6-luna"))]
    pub model: Option<String>,
    /// How many of its messages in this conversation are unread.
    pub unread: usize,
    /// The private conversation with it: a mission that never ends. Messages are
    /// in its journal. Write there with the action `say`.
    pub conversation: Mission,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct NewColleague {
    /// Can't be blank.
    #[cfg_attr(feature = "openapi", schema(example = "Ada"))]
    pub name: String,
    /// See [`Instructions`].
    #[serde(default)]
    pub instructions: String,
    /// See [`ModelChoice`].
    #[serde(default)]
    pub model: Option<String>,
}

/// Which server this is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Version {
    #[cfg_attr(feature = "openapi", schema(example = "1.4.2"))]
    pub version: String,
}

/// A language model that colleagues can rely on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Model {
    #[cfg_attr(feature = "openapi", schema(example = "openai/gpt-6-luna"))]
    pub id: String,
    /// Who runs it.
    #[cfg_attr(feature = "openapi", schema(example = "openai"))]
    pub provider: String,
    #[cfg_attr(feature = "openapi", schema(example = "GPT-6 Luna"))]
    pub name: String,
    /// Null if it is not known.
    pub price: Option<Price>,
    /// Whether colleagues rely on it unless told otherwise. Only one is.
    pub is_default: bool,
}

/// Which model to rely on, from the next decision on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ModelChoice {
    /// The id of a [`Model`]. Null for the usual one: the one of the colleague for a mission
    /// or a conversation, the one of the server for a colleague. It can't be left out.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "openapi", schema(required, example = "openai/gpt-6-luna"))]
    pub model: Option<String>,
}

/// Longest instructions, in characters.
pub const MAX_INSTRUCTIONS: usize = 4_000;

/// Most notes that an agent keeps in mind.
pub const MAX_NOTES: usize = 20;
/// Longest title of a note, in characters.
pub const MAX_NOTE_TITLE: usize = 80;
/// Longest text of a note, in characters.
pub const MAX_NOTE_TEXT: usize = 1_000;

/// The role of a colleague and how to behave, in its conversation and all its
/// missions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Instructions {
    /// At most 4000 characters. Empty for none.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "You are our accountant. Be formal.")
    )]
    pub instructions: String,
}

/// When a colleague looks by itself at what could help the human, from Monday to Friday. It
/// only reads, and writes a single message if it has something to propose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Round {
    /// To the minute, in the time zone of the server. Null for never. It can't be left out.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "openapi",
        schema(required, value_type = Option<String>, example = "09:00:00")
    )]
    pub at: Option<Time>,
}

/// An objective given to a colleague.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Mission {
    pub id: Uuid,
    /// Null if nobody is in charge of it. This never happens to a conversation.
    pub colleague_id: Option<Uuid>,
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
    /// Whether it waits because its colleague is on leave, whatever its state.
    #[serde(default)]
    pub away: bool,
    /// Number of entries in its journal.
    pub journal_len: usize,
    /// The sprint that is running. Null if there is none.
    #[serde(default)]
    pub sprint: Option<Sprint>,
    /// In a conversation, what the colleague told the human it would do and has yet to do,
    /// the oldest first.
    #[serde(default)]
    pub promises: Vec<Promise>,
    /// The id of its own [`Model`]. Null for the one of its colleague.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = "anthropic/claude-sonnet-5-6"))]
    pub model: Option<String>,
}

/// A time during which a colleague decides nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Leave {
    /// The day it is back, for the server: tomorrow at the earliest. Null to wait for the
    /// human. It can't be left out.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "openapi",
        schema(required, value_type = Option<String>, format = Date, example = "2027-01-04")
    )]
    pub back: Option<Date>,
}

/// The longest that [`AutoLeave`] can wait.
pub const MAX_IDLE_DAYS: u32 = 365;

/// When all colleagues go on leave by themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct AutoLeave {
    /// After how many days without any action of the human, from 1 to 365. Null for never. It
    /// can't be left out.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "openapi", schema(required, example = 5))]
    pub days: Option<u32>,
}

/// Something that a colleague will do for the human.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Promise {
    #[cfg_attr(feature = "openapi", schema(example = "Send the sales report"))]
    pub title: String,
    /// When it must be done. It is late afterwards.
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub due: Timestamp,
}

/// What happens to a [`Promise`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum PromiseChange {
    /// It is new, or its time changes.
    Made,
    Kept,
    /// It is given up, or no longer wanted.
    Dropped,
}

/// A long task cut into steps, done one after the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Sprint {
    /// Tells it from the other sprints of the mission.
    pub number: usize,
    /// In order.
    pub steps: Vec<Step>,
}

impl Sprint {
    /// Position of the step being done. `None` once the sprint is over.
    pub fn current(&self) -> Option<usize> {
        let mut steps = self.steps.iter();
        steps.position(|step| step.status == StepStatus::Active)
    }

    /// How many steps are done.
    pub fn done(&self) -> usize {
        let steps = self.steps.iter();
        steps.filter(|step| step.status == StepStatus::Done).count()
    }
}

/// A part of a sprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Step {
    #[cfg_attr(feature = "openapi", schema(example = "Write the report"))]
    pub title: String,
    pub status: StepStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    /// Being done, or about to be once the agent acts again.
    Active,
    Done,
    /// Given up before its end. The next ones stay pending.
    Stopped,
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
    /// Nothing to do until a human writes.
    Idle,
    /// The mission is active, but has no colleague.
    Unassigned,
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
    /// See [`ModelChoice`].
    #[serde(default)]
    pub model: Option<String>,
}

/// Who is in charge of a mission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Assignment {
    /// Null for nobody. It can't be left out.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "openapi", schema(required))]
    pub colleague_id: Option<Uuid>,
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
    /// Write to the agent, which is woken up to read it. It never approves
    /// anything: if an approval is pending, the agent reads it afterwards.
    Say {
        /// At most 4000 characters. Can't be blank.
        text: String,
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

/// What a mission tells the human, in the conversation of its colleague.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Report {
    Said {
        text: String,
    },
    /// It waits for an answer.
    Asked {
        question: String,
    },
    /// It waits for an approval, to give on the mission itself.
    NeedsApproval {
        skill: String,
    },
    Completed {
        summary: String,
    },
    /// Its colleague reached its monthly limit, and does nothing until then.
    OutOfBudget {
        #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
        until: Timestamp,
    },
    /// Its sprint started, progressed or ended. This is how it is now. It does not
    /// count as unread.
    Sprint {
        sprint: Sprint,
    },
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
    /// A human wrote to the agent.
    HumanSaid {
        text: String,
        channel: Channel,
    },
    /// The human asked something about this mission in the conversation with its
    /// colleague, who passed it on.
    Requested {
        text: String,
    },
    /// In a conversation: a mission of the colleague told the human something.
    MissionReported {
        mission: Uuid,
        objective: String,
        report: Report,
    },
    /// The agent wrote to the human.
    AgentSaid {
        text: String,
        channel: Channel,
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
    /// A sprint started, progressed or ended. This is how it is now.
    SprintChanged {
        sprint: Sprint,
    },
    /// The agent promised something to the human, or ended a promise.
    PromiseChanged {
        title: String,
        change: PromiseChange,
    },
    /// The agent looks by itself at what could help the human.
    RoundStarted,
    /// The agent works on this project from now on.
    ProjectOpened {
        project: Uuid,
        name: String,
    },
    /// The agent explained something to those who work on its project.
    ProjectNoted {
        text: String,
    },
    /// The agent asked for a review of these files, and waits for it.
    ReviewStarted {
        files: Vec<String>,
    },
    /// The reviewer read something by itself.
    ReviewerRead {
        skill: String,
        input: String,
        /// Why it failed, if so.
        output: String,
    },
    /// The review is done.
    Reviewed {
        /// What was compared, and with what.
        checks: Vec<String>,
        /// Empty if all is right.
        findings: Vec<Finding>,
    },
    /// The review could not start or be finished.
    ReviewStopped {
        reason: String,
    },
    /// The LLM failed to decide. The agent retries later.
    BrainFailed {
        error: String,
    },
    /// The agent acted too much in a row, and was put to sleep.
    StepLimitReached,
    /// The colleague reached its monthly limit: the agent does nothing until then,
    /// or until the limit changes.
    OutOfBudget {
        #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
        until: Timestamp,
    },
    Slept {
        #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
        until: Timestamp,
    },
    /// The agent has nothing to do until a human writes.
    Idled,
    /// The agent chose what wakes it up, instead of what it followed before.
    Followed {
        /// Such as `new_mail`.
        signals: Vec<String>,
    },
    /// Something that the agent follows happened.
    Signaled {
        signal: String,
        text: String,
    },
    /// The mission was given to a colleague.
    Assigned {
        /// Its name.
        colleague: String,
    },
    /// The mission was taken away from its colleague.
    Unassigned,
    /// The human agreed to replace the objective of the mission.
    Redefined {
        /// The new one.
        objective: String,
    },
    Completed {
        summary: String,
    },
}

/// A problem that a reviewer found in a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Finding {
    /// The words concerned, or a place.
    pub quote: String,
    pub problem: String,
    /// What proves it.
    pub evidence: String,
}

/// Where a message is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// Between the human and this agent.
    Private,
    /// Shared by the human and all colleagues.
    General,
}

/// The channel shared with all colleagues.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct GeneralChannel {
    /// How many messages of colleagues are unread.
    pub unread: usize,
    /// Whether all colleagues are on leave because the human did nothing for long, see
    /// [`AutoLeave`]. A message calls them back.
    #[serde(default)]
    pub away: bool,
    /// Null unless the [`Budget`] of the month is almost spent, or is spent.
    #[serde(default)]
    pub budget: Option<BudgetAlert>,
}

/// What the human has read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ReadMark {
    /// Time of the last message read. An earlier one than before changes nothing.
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub until: Timestamp,
}

/// A message of the general channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct GeneralMessage {
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub at: Timestamp,
    /// Id of the colleague who wrote it. Null for the human.
    pub author: Option<Uuid>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct NewMessage {
    /// At most 4000 characters. Can't be blank.
    #[cfg_attr(feature = "openapi", schema(example = "@Ada, any news?"))]
    pub text: String,
}

/// A message that was sent to the general channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Delivery {
    pub message: GeneralMessage,
    /// Ids of the colleagues who got it. Paused ones don't.
    pub recipients: Vec<Uuid>,
}

/// How agents are set up and what they cost, as estimated from the published
/// prices. All amounts are in millionths of a dollar, taxes excluded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Administration {
    /// Version of the API.
    pub version: String,
    pub setup: Setup,
    /// Sites that agents read without asking, in addition to those of the setup.
    #[serde(default)]
    pub sites: Vec<String>,
    /// When all colleagues go on leave by themselves. Always there.
    #[serde(default)]
    pub auto_leave: Option<AutoLeave>,
    /// The commands that can't be run on the computers of the human. Always there.
    #[serde(default)]
    pub blocked_commands: Option<Vec<String>>,
    /// What all colleagues can spend together. Always there.
    #[serde(default)]
    pub budget: Option<Budget>,
    /// All plugins, including those that are not used.
    #[serde(default)]
    pub plugins: Vec<Plugin>,
    /// Since the start of the month.
    pub month: Spent,
    /// The last 30 days, today being the last one.
    pub days: Vec<DaySpending>,
    /// All colleagues, since the start of the month.
    pub colleagues: Vec<ColleagueSpending>,
    /// Missions that cost something since the start of the month, the costliest
    /// first. Conversations are left out.
    pub missions: Vec<MissionSpending>,
}

/// A text in several languages, by code: `en` is always there.
///
/// Plugins speak to the human through apps that don't know them, each in its own
/// language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[cfg_attr(feature = "openapi", schema(example = json!({ "en": "Bot key", "fr": "Clé du bot" })))]
pub struct Text(BTreeMap<String, String>);

impl Text {
    /// Used for the languages that a text lacks.
    const FALLBACK: &str = "en";

    /// The same text in all languages, such as an error of another program.
    pub fn untranslated(text: impl Into<String>) -> Self {
        Self(BTreeMap::from([(Self::FALLBACK.into(), text.into())]))
    }

    /// Adds or replaces a language.
    #[must_use]
    pub fn with(mut self, language: &str, text: impl Into<String>) -> Self {
        self.0.insert(language.into(), text.into());
        self
    }

    /// In this language, or else in English.
    pub fn get(&self, language: &str) -> &str {
        let text = self.0.get(language).or_else(|| self.0.get(Self::FALLBACK));
        text.map_or("", String::as_str)
    }
}

/// In English.
impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.get(Self::FALLBACK))
    }
}

/// Something that adds features to the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Plugin {
    #[cfg_attr(feature = "openapi", schema(example = "telegram"))]
    pub id: String,
    pub name: String,
    pub description: Text,
    /// The only sites that it can reach, besides one that a setting may hold.
    pub hosts: Vec<String>,
    /// What to fill in to use it. Their values are never given.
    pub settings: Vec<PluginSetting>,
    /// Those that are filled in, oldest first.
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// Whether more accounts can be added, each for some colleagues or all.
    #[serde(default)]
    pub has_many: bool,
    /// Whether the human chooses the tools of each account. All of them then need a name,
    /// even the first one.
    #[serde(default)]
    pub has_choice: bool,
    /// The status of its first account.
    pub status: PluginStatus,
}

/// Highest number of characters in the name of an [`Account`].
pub const MAX_ACCOUNT_NAME: usize = 40;

/// A service to which a plugin is linked, with its own values of the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Account {
    /// It never changes. That of its plugin, unless this one already had an account.
    #[cfg_attr(feature = "openapi", schema(example = "google-calendar__work"))]
    pub id: String,
    /// Tells it from the others of the plugin. May be empty.
    #[cfg_attr(feature = "openapi", schema(example = "Work"))]
    pub name: String,
    /// The only colleagues who can use it. Null for all, including those to come.
    pub colleagues: Option<Vec<Uuid>>,
    pub status: PluginStatus,
    /// Those that can be chosen, see [`Plugin::has_choice`].
    #[serde(default)]
    pub tools: Vec<AccountTool>,
}

/// A tool that the human can give to colleagues.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct AccountTool {
    #[cfg_attr(feature = "openapi", schema(example = "create_issue"))]
    pub name: String,
    /// The start of what the service says of it. It may not be true.
    pub description: String,
    pub access: ToolAccess,
}

/// How colleagues can use a tool.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub enum ToolAccess {
    /// They don't see it.
    #[default]
    Off,
    /// The human approves each use.
    Ask,
    /// They use it as they wish.
    Always,
}

/// How colleagues can use the tools of an account, by name. They don't see the others.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ToolChoice {
    pub tools: BTreeMap<String, ToolAccess>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct NewAccount {
    /// Can't be blank, nor the one of another account of the plugin.
    #[cfg_attr(feature = "openapi", schema(example = "Work"))]
    pub name: String,
    /// See [`PluginValues`].
    pub values: BTreeMap<String, String>,
}

/// What can be changed in an [`Account`] without filling in its settings again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct AccountDetails {
    /// Can't be the one of another account of the plugin.
    #[cfg_attr(feature = "openapi", schema(example = "Work"))]
    pub name: String,
    /// See [`Account::colleagues`]. It can't be left out.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "openapi", schema(required))]
    pub colleagues: Option<Vec<Uuid>>,
}

/// Something to fill in, to be drawn without knowing the plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct PluginSetting {
    pub key: String,
    pub label: Text,
    /// How to find it.
    pub help: Text,
    pub kind: SettingKind,
    /// Whether it can be left out.
    #[serde(default)]
    pub is_optional: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub enum SettingKind {
    /// A text that must not be shown.
    Secret,
    /// A text. Those of newer versions are shown as such.
    #[serde(other)]
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub enum PluginStatus {
    /// Its settings are not filled in.
    Off,
    Starting,
    /// The human has to open this address to finish.
    ToLink {
        text: Text,
        url: String,
    },
    On {
        text: Text,
    },
    /// It tries again by itself.
    Failed {
        error: Text,
    },
}

/// Values of the settings of a plugin, by key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct PluginValues {
    pub values: BTreeMap<String, String>,
}

/// What a plugin says of its test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct PluginTest {
    pub text: Text,
}

/// What can only be changed on the server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Setup {
    /// Who runs the model that colleagues rely on unless told otherwise.
    #[cfg_attr(feature = "openapi", schema(example = "mistral"))]
    pub provider: String,
    #[cfg_attr(feature = "openapi", schema(example = "mistral-small-latest"))]
    pub model: String,
    /// Null if it is not known: what is spent is not either.
    pub price: Option<Price>,
    /// Sites that agents read without asking.
    pub web_sites: Vec<String>,
}

/// Price of a million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Price {
    /// Read by the model.
    pub input: u64,
    /// Written by the model.
    pub output: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Spent {
    /// In millionths of a dollar.
    pub cost: u64,
    /// Number of requests to the model.
    pub requests: u64,
    /// Those among them whose price was not known: they are not in the cost.
    pub unpriced: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct DaySpending {
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = Date))]
    pub date: Date,
    pub spent: Spent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ColleagueSpending {
    /// Null for all those that were deleted.
    pub colleague_id: Option<Uuid>,
    pub spent: Spent,
    /// See [`Cap`].
    pub cap: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct MissionSpending {
    pub mission_id: Uuid,
    pub objective: String,
    pub spent: Spent,
}

/// Highest limit, in millionths of a dollar: a million dollars.
pub const MAX_CAP: u64 = 1_000_000_000_000;

/// What a colleague can spend each month. Once this is reached, it does nothing
/// until the next month: its last request may exceed it a little.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Cap {
    /// In millionths of a dollar. Null for no limit. It can't be left out.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "openapi", schema(required, example = 5_000_000))]
    pub monthly: Option<u64>,
}

/// What all colleagues can spend together each month. Once this is reached, they do nothing
/// until the next month: their last requests may exceed it a little.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Budget {
    /// In millionths of a dollar. Null for no limit. It can't be left out.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "openapi", schema(required, example = 20_000_000))]
    pub monthly: Option<u64>,
    /// From which percentage of it the human is alerted, from 1 to 99. Null to be alerted only
    /// once it is spent. It can't be left out.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "openapi", schema(required, example = 80))]
    pub alert: Option<u8>,
}

/// Tells that a [`Budget`] is almost spent, or is spent if both amounts are the same or the
/// first one is higher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct BudgetAlert {
    /// Since the start of the month, in millionths of a dollar.
    pub spent: u64,
    /// See [`Budget`].
    pub monthly: u64,
}

impl BudgetAlert {
    /// Whether nothing is left.
    pub fn is_reached(self) -> bool {
        self.spent >= self.monthly
    }
}

/// The commands that can't be run on the computers of the human, even if they approve them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct BlockedCommands {
    /// At most 200 commands, such as `sudo`, or their first words, such as `git push`. A final
    /// `*` stands for any end.
    pub commands: Vec<String>,
}

/// A computer on which colleagues can ask to run commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Computer {
    /// Its system and its shell, for colleagues to write commands that work there.
    #[cfg_attr(feature = "openapi", schema(example = "macOS, zsh"))]
    pub system: String,
}

/// Asks for a command that the human just approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct CommandClaim {
    pub mission_id: Uuid,
    /// Exactly the one that was approved.
    pub command: String,
}

/// Replies to a [`CommandClaim`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ClaimedCommand {
    /// Identifies it, to give its result. Null if it must not be run: it is not waited for, or
    /// not yet.
    pub id: Option<Uuid>,
}

/// What came out of a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct CommandOutcome {
    /// Zero if it worked. Null if it was stopped, or did not start.
    #[serde(default)]
    pub code: Option<i32>,
    /// What it printed.
    pub output: String,
    /// Whether it printed more than that.
    #[serde(default)]
    pub is_cut: bool,
}

/// What several colleagues do together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Project {
    pub id: Uuid,
    pub name: String,
    /// Where its files are in the workspace, once there are some. Null if there is no
    /// workspace.
    #[serde(default)]
    pub folder: Option<String>,
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub created_at: Timestamp,
    /// When something was last done in it.
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub updated_at: Timestamp,
    /// Number of activities in its history.
    pub history_len: usize,
}

/// The name to give to a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ProjectName {
    /// Up to 80 characters. No other project can have it, whatever the case.
    pub name: String,
}

/// Where to move a file or a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct FileMove {
    /// Its path in the workspace.
    #[cfg_attr(feature = "openapi", schema(example = "reports/january.pdf"))]
    pub from: String,
    /// Its new path, name included.
    #[cfg_attr(feature = "openapi", schema(example = "archives/january.pdf"))]
    pub to: String,
}

/// Biggest file that can be sent, in bytes.
pub const MAX_FILE: usize = 20 * 1024 * 1024;

/// Folder of a project where the human puts what colleagues must know.
pub const RESOURCES: &str = "ressources";

/// A folder of the workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Folder {
    /// Empty for the workspace itself.
    pub path: String,
    /// The one that this folder belongs to.
    pub project: Option<Project>,
    /// All of them if this is the workspace itself, the latest active first.
    pub projects: Vec<Project>,
    /// Folders first, by name. In the workspace itself, the folder that holds those of
    /// projects is only there if it holds something else.
    pub entries: Vec<FolderEntry>,
    /// How many entries are left out.
    pub omitted: usize,
}

/// A file or a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct FolderEntry {
    pub name: String,
    pub path: String,
    /// In bytes. Null for a folder.
    pub size: Option<u64>,
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub modified_at: Timestamp,
    /// Who created this file, even if it was deleted since. Null if no colleague did.
    pub colleague_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct HistoryPage {
    pub activities: Vec<Activity>,
    /// `from` of the next page. Null if this is the last one.
    pub next: Option<usize>,
}

/// What someone did in a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Activity {
    pub position: usize,
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub at: Timestamp,
    /// Id of the mission or the conversation whose journal has the details. The
    /// conversation may have been deleted since, with its colleague.
    pub mission: Uuid,
    /// Null for the human.
    pub author: Option<Member>,
    pub action: ProjectAction,
}

/// A colleague who took part in a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct Member {
    /// It may have been deleted since.
    pub id: Uuid,
    /// Its name at that time.
    pub name: String,
}

/// The texts of colleagues and the inputs of skills are cut. Those of the human are not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProjectAction {
    /// The human asked for something.
    Requested {
        text: String,
    },
    /// The human answered a question.
    Answered {
        question: String,
        answer: String,
    },
    /// The human allowed a skill to run.
    Approved {
        skill: String,
        input: String,
    },
    /// The human refused a skill.
    Denied {
        skill: String,
        reason: String,
    },
    /// The colleague started to take part in the project.
    Joined,
    /// It cut its work into steps, or changed those that are left.
    Planned {
        steps: Vec<String>,
    },
    StepFinished {
        title: String,
    },
    /// It gave up its plan at this step.
    StepStopped {
        title: String,
    },
    /// It ran a skill.
    Used {
        skill: String,
        input: String,
    },
    /// It ran a skill, which failed.
    Failed {
        skill: String,
        input: String,
        error: String,
    },
    /// It asked a question to the human.
    Asked {
        question: String,
    },
    /// It wrote to the human.
    Said {
        text: String,
    },
    /// It explained something, such as a choice. This is only its opinion.
    Noted {
        text: String,
    },
    /// It had these files reviewed.
    SentToReview {
        files: Vec<String>,
    },
    /// The reviewer, not the colleague, found these problems. Empty if there are none.
    Reviewed {
        problems: Vec<String>,
    },
    /// The review could not be done.
    ReviewStopped {
        reason: String,
    },
    /// It ended its mission.
    Completed {
        summary: String,
    },
}

/// Something changed: what is known about it must be read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Update {
    /// Anything may have changed. Always the first update, as nothing is known
    /// about what happened before.
    Everything,
    /// A mission or a conversation, its journal or its notes.
    Mission { id: Uuid },
    /// There is a new message in the general channel.
    General,
    /// The history of a project.
    Project { id: Uuid },
}

/// Whether a message names someone, as in `@Ada`, whatever the case.
///
/// ```
/// assert!(protocol::mentions("Any news, @ada?", "Ada"));
/// assert!(!protocol::mentions("@Adam", "Ada"));
/// assert!(!protocol::mentions("me@ada", "Ada"));
/// ```
pub fn mentions(text: &str, name: &str) -> bool {
    let text = text.to_lowercase();
    let mention = format!("@{}", name.trim().to_lowercase());
    text.match_indices(&mention).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + mention.len()..].chars().next();
        [before, after]
            .iter()
            .flatten()
            .all(|character| !character.is_alphanumeric())
    })
}

/// Body of all errors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ErrorBody {
    /// Stable identifier, to be used by programs.
    #[cfg_attr(feature = "openapi", schema(example = "unknown_mission"))]
    pub code: String,
    /// Explanation for humans, in English. It may change.
    pub message: String,
    /// The same one in other languages, if it comes from a plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Text>,
}
