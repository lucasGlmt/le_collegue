//! Talks to the API.
//!
//! - [`Api`] is everything that can be asked to it;
//! - [`Http`] asks a running API;
//! - [`Demo`] pretends to, with made-up missions: it helps to design and test
//!   interfaces without any API nor LLM.
//!
//! Calls block: don't make them from the thread of an interface.

#![warn(missing_docs)]

mod compatibility;
mod demo;
mod demo_files;
mod http;
mod releases;

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::Time;
use protocol::{
    AccountDetails, Action, Administration, Budget, Colleague, CommandOutcome, Computer, Delivery,
    Folder, GeneralChannel, GeneralMessage, HistoryPage, JournalPage, Leave, Mission, Model,
    NewAccount, Note, Project, Text, ToolChoice, Update,
};
use thiserror::Error;
use uuid::Uuid;

pub use compatibility::{VERSION, is_outdated};
pub use demo::Demo;
pub use http::Http;
pub use releases::{Needs, Release, latest};

/// Errors returned by an [`Api`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Error {
    /// The address is not usable.
    #[error("invalid address: {0}")]
    InvalidAddress(String),
    /// No API answers, or not in time.
    #[error("the API can't be reached: {0}")]
    Unreachable(String),
    /// The API refused the token.
    #[error("the token is wrong")]
    Unauthorized,
    /// The API has a version that this client can't use.
    #[error("the API has the version {server:?}, which is not compatible")]
    Incompatible {
        /// Its version. Empty if it is too old to tell.
        server: String,
        /// Whether the API must be updated, rather than the client.
        is_older: bool,
    },
    /// The API refused the request.
    #[error("{message}")]
    Refused {
        /// Stable identifier, see [`protocol::ErrorBody`].
        code: String,
        /// Explanation, in English.
        message: String,
    },
    /// A plugin does not work, for this reason.
    #[error("the plugin failed: {0}")]
    Plugin(Text),
    /// The answer is not understood: the API may have another version.
    #[error("unexpected answer: {0}")]
    InvalidResponse(String),
}

/// What changes, as it happens.
pub type Updates = Box<dyn Iterator<Item = Update> + Send>;

/// What can be asked to the API. See its documentation for the details.
#[allow(clippy::missing_errors_doc)] // Any `Error`.
pub trait Api: Send + Sync {
    /// The version of the API.
    fn version(&self) -> Result<String, Error>;

    /// All colleagues, oldest first.
    fn colleagues(&self) -> Result<Vec<Colleague>, Error>;

    /// Adds a colleague, to which one can write in its conversation.
    /// It relies on the model of the server without a `model`.
    fn create_colleague(
        &self,
        name: &str,
        instructions: &str,
        model: Option<&str>,
    ) -> Result<Colleague, Error>;

    /// The models that colleagues can rely on.
    fn models(&self) -> Result<Vec<Model>, Error>;

    /// Chooses the model that a colleague usually relies on. `None` for the one of the
    /// server.
    fn set_model(&self, colleague: Uuid, model: Option<&str>) -> Result<Colleague, Error>;

    /// Chooses the model of a mission or a conversation. `None` for the one of its colleague.
    fn set_mission_model(&self, id: Uuid, model: Option<&str>) -> Result<Mission, Error>;

    /// Replaces the role of a colleague and how to behave.
    fn instruct(&self, id: Uuid, instructions: &str) -> Result<Colleague, Error>;

    /// Chooses when a colleague looks by itself at what could help the human, to the minute.
    /// `None` for never.
    fn set_round(&self, id: Uuid, at: Option<Time>) -> Result<Colleague, Error>;

    /// Puts a colleague on leave, or ends its leave with `None`.
    fn set_leave(&self, id: Uuid, leave: Option<Leave>) -> Result<Colleague, Error>;

    /// Deletes a colleague and its conversation. Its missions are kept, without
    /// any colleague.
    fn delete_colleague(&self, id: Uuid) -> Result<(), Error>;

    /// All missions, oldest first, without the conversations with colleagues.
    fn missions(&self) -> Result<Vec<Mission>, Error>;

    /// A single mission.
    fn mission(&self, id: Uuid) -> Result<Mission, Error>;

    /// Adds a mission, as a draft. It relies on the model of its colleague without a `model`.
    fn create_mission(
        &self,
        colleague: Uuid,
        objective: &str,
        model: Option<&str>,
    ) -> Result<Mission, Error>;

    /// Gives a mission to a colleague, or to nobody.
    fn assign(&self, id: Uuid, colleague: Option<Uuid>) -> Result<Mission, Error>;

    /// A page of a journal, from the position `from`.
    fn journal(&self, id: Uuid, from: usize) -> Result<JournalPage, Error>;

    /// The notes of a mission, by title.
    fn notes(&self, id: Uuid) -> Result<Vec<Note>, Error>;

    /// The latest messages of the general channel, oldest first.
    fn general(&self) -> Result<Vec<GeneralMessage>, Error>;

    /// What there is to know about the general channel, besides its messages.
    fn general_channel(&self) -> Result<GeneralChannel, Error>;

    /// How many messages of the general channel are unread.
    fn general_unread(&self) -> Result<usize, Error> {
        Ok(self.general_channel()?.unread)
    }

    /// Remembers that the general channel is read until this time.
    fn mark_general_read(&self, until: Timestamp) -> Result<(), Error>;

    /// Remembers that the conversation with a colleague is read until this time.
    fn mark_read(&self, colleague: Uuid, until: Timestamp) -> Result<(), Error>;

    /// Writes to all colleagues, or to those that are named, such as `@Ada`.
    fn announce(&self, text: &str) -> Result<Delivery, Error>;

    /// How agents are set up and what they cost.
    fn administration(&self) -> Result<Administration, Error>;

    /// Chooses after how many days without the human all colleagues go on leave. `None` for
    /// never.
    fn set_auto_leave(&self, days: Option<u32>) -> Result<(), Error>;

    /// Changes what all colleagues can spend together each month, and when to alert the human.
    fn set_budget(&self, budget: Budget) -> Result<(), Error>;

    /// Chooses the commands that can't be run on the computers of the human.
    fn block_commands(&self, commands: &[String]) -> Result<(), Error>;

    /// Tells that colleagues can ask to run commands on this computer. To be repeated each
    /// minute.
    fn offer_computer(&self, id: Uuid, computer: &Computer) -> Result<(), Error>;

    /// Tells that they no longer can.
    fn withdraw_computer(&self, id: Uuid) -> Result<(), Error>;

    /// Asks for a command that the human just approved here. `None` if no mission waits for
    /// it, or not yet: it must then not be run.
    fn claim_command(&self, mission: Uuid, command: &str) -> Result<Option<Uuid>, Error>;

    /// Gives the result of such a command.
    fn finish_command(&self, id: Uuid, outcome: &CommandOutcome) -> Result<(), Error>;

    /// Changes what a colleague can spend each month, in millionths of a dollar.
    /// `None` for no limit.
    fn set_cap(&self, colleague: Uuid, monthly: Option<u64>) -> Result<(), Error>;

    /// Lets agents read a site and its subdomains without asking.
    fn trust_site(&self, domain: &str) -> Result<(), Error>;

    /// Makes agents ask again before reading a site.
    fn distrust_site(&self, domain: &str) -> Result<(), Error>;

    /// Fills in the settings of an account, or of the first one of a plugin, and starts it.
    fn set_up_plugin(&self, id: &str, values: &BTreeMap<String, String>) -> Result<(), Error>;

    /// Adds an account to a plugin and starts it.
    fn add_account(&self, plugin: &str, new: &NewAccount) -> Result<(), Error>;

    /// Renames an account and chooses who can use it.
    fn change_account(&self, id: &str, new: &AccountDetails) -> Result<(), Error>;

    /// Chooses the tools of an account that colleagues can use, and how.
    fn choose_tools(&self, id: &str, new: &ToolChoice) -> Result<(), Error>;

    /// Stops an account, or the first one of a plugin, and forgets its settings.
    fn remove_plugin(&self, id: &str) -> Result<(), Error>;

    /// Checks that a plugin works and says what it did: with these settings,
    /// without keeping them, or with its current ones if there are none.
    fn test_plugin(&self, id: &str, values: &BTreeMap<String, String>) -> Result<Text, Error>;

    /// The content of a file named in a message.
    fn file(&self, path: &str) -> Result<Vec<u8>, Error>;

    /// What a folder of the workspace holds. The empty path is the workspace itself.
    fn folder(&self, path: &str) -> Result<Folder, Error>;

    /// The latest active first.
    fn projects(&self) -> Result<Vec<Project>, Error>;

    /// A page of the history of a project, from the position `from`.
    fn project_history(&self, id: Uuid, from: usize) -> Result<HistoryPage, Error>;

    /// Creates a project.
    fn create_project(&self, name: &str) -> Result<Project, Error>;

    /// Gives another name to a project.
    fn rename_project(&self, id: Uuid, name: &str) -> Result<Project, Error>;

    /// Deletes a project and its history, and its folder if `with_files`.
    fn delete_project(&self, id: Uuid, with_files: bool) -> Result<(), Error>;

    /// Saves a file. It replaces another one only if `replace`.
    fn save_file(&self, path: &str, content: &[u8], replace: bool) -> Result<(), Error>;

    /// Creates a folder.
    fn create_folder(&self, path: &str) -> Result<(), Error>;

    /// Moves or renames a file or a folder, without replacing anything.
    fn move_file(&self, from: &str, to: &str) -> Result<(), Error>;

    /// Deletes a file, or a folder with all it holds.
    fn delete_file(&self, path: &str) -> Result<(), Error>;

    /// Watches what changes. The first update comes at once, then each one blocks
    /// until something changes. It ends when the API stops.
    fn updates(&self) -> Result<Updates, Error>;

    /// Acts on a mission, and returns it once this is done.
    fn act(&self, id: Uuid, action: &Action) -> Result<Mission, Error>;
}

/// Domains are part of addresses: refuses what would change these. The API checks
/// the rest.
fn check_domain(domain: &str) -> Result<(), Error> {
    let is_allowed = |c: char| c.is_ascii_alphanumeric() || "-._".contains(c);
    if domain.trim_matches('.').contains('.') && domain.chars().all(is_allowed) {
        return Ok(());
    }
    Err(Error::Refused {
        code: "invalid_site".into(),
        message: format!("{domain:?} is not a domain such as example.com"),
    })
}
