//! What adds features to the server without being part of it.
//!
//! A [`Plugin`] describes what it needs in its [`Manifest`]: the app draws its
//! settings from that, without knowing it. It reaches nothing by itself, only
//! what its [`Host`] gives: the sites that it announced, and a few values that
//! are kept for it. It never sees the secrets among its settings.
//!
//! Plugins keep nothing in memory, and only exchange texts and simple values.
//! They are part of the program for now, but this is what will let them be
//! separate files, run in isolation.

#![warn(missing_docs)]

mod i18n;
mod network;
mod telegram;

use std::error::Error;
use std::fmt;

use protocol::{PluginStatus, SettingKind, Text};
use serde_json::Value;

pub use network::Network;
pub use telegram::Telegram;

/// Why something does not work, explained to the human.
///
/// Any other error can be turned into it with `?`: it is then not translated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem(pub Text);

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

// This is why `Problem` can't be an `Error` itself.
impl<E: Error> From<E> for Problem {
    fn from(error: E) -> Self {
        Self(Text::untranslated(error.to_string()))
    }
}

/// Links the conversations with colleagues to another service.
///
/// Its methods may be called at the same time, from several threads. The texts that
/// they return are in all the languages that the plugin speaks: the app chooses.
pub trait Plugin: Send + Sync {
    /// Describes the plugin. This never changes.
    fn manifest(&self) -> Manifest;

    /// Checks that the service answers with these settings, and says what was done.
    ///
    /// # Errors
    ///
    /// Why it does not work.
    fn test(&self, host: &dyn Host) -> Result<Text, Problem>;

    /// Whether everything is ready, or what the human still has to do. Asked before
    /// each [`receive`](Self::receive).
    ///
    /// # Errors
    ///
    /// Any failure. This is tried again later.
    fn status(&self, host: &dyn Host) -> Result<PluginStatus, Problem>;

    /// Waits for what the human writes from the service, for 30 seconds at most.
    /// Messages of anyone else must be left out.
    ///
    /// # Errors
    ///
    /// Any failure. This is tried again later.
    fn receive(&self, host: &dyn Host) -> Result<Vec<Incoming>, Problem>;

    /// Sends a message of a colleague to the human. Only called once
    /// [ready](PluginStatus::On).
    ///
    /// # Errors
    ///
    /// Any failure. This is tried again later.
    fn send(&self, host: &dyn Host, message: &Outgoing<'_>) -> Result<(), Problem>;

    /// Tells something to the human about a conversation, in the language that they use
    /// there. `thread` is the same as in [`Outgoing`].
    ///
    /// # Errors
    ///
    /// Any failure. This is tried again later.
    fn tell(&self, host: &dyn Host, text: &Text, thread: Option<&str>) -> Result<(), Problem>;
}

/// What a colleague writes to the human.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outgoing<'a> {
    /// The name of the colleague.
    pub author: &'a str,
    /// What it says.
    pub text: &'a str,
    /// Identifies a private conversation, `None` for the general channel. It is given
    /// back with the replies of the human, and means nothing to the plugin.
    pub thread: Option<&'a str>,
}

/// What the human writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    /// What they say.
    pub text: String,
    /// The one of the message that they reply to, if it was private.
    pub thread: Option<String>,
}

/// What a plugin is, and all that it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Identifies the plugin, and what is kept for it.
    pub id: String,
    /// Shown to the human. It is the same in all languages.
    pub name: String,
    /// What it is for, in a sentence.
    pub description: Text,
    /// The only sites that it can reach, over HTTPS.
    pub hosts: Vec<String>,
    /// What the human has to fill in. All are required.
    pub settings: Vec<Setting>,
}

/// Something that the human has to fill in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    /// Identifies it in the plugin.
    pub key: String,
    /// Its name.
    pub label: Text,
    /// How to find it.
    pub help: Text,
    /// What it holds.
    pub kind: SettingKind,
}

/// What a plugin can do outside.
pub trait Host {
    /// Sends JSON to one of the sites of the [`Manifest`]. `{key}` in the address
    /// is replaced by the value of this setting: this is the only way to use a
    /// secret.
    ///
    /// # Errors
    ///
    /// If the address is not allowed, or nobody answers. Whatever the status, an
    /// answer is not an error.
    fn post(&self, url: &str, body: &Value) -> Result<Answer, Problem>;

    /// A value kept for the plugin, until its settings change.
    ///
    /// # Errors
    ///
    /// If it can't be read.
    fn load(&self, key: &str) -> Result<Option<String>, Problem>;

    /// Keeps a value for the plugin.
    ///
    /// # Errors
    ///
    /// If it can't be saved, or the plugin was stopped meanwhile.
    fn save(&self, key: &str, value: &str) -> Result<(), Problem>;
}

/// What a site answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The status of HTTP.
    pub status: u16,
    /// Null if it is not JSON.
    pub body: Value,
}
