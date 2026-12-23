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

mod network;
mod telegram;

use std::error::Error;

use protocol::{PluginStatus, SettingKind};
use serde_json::Value;

pub use network::Network;
pub use telegram::Telegram;

/// Any error, explained to the human.
pub type BoxError = Box<dyn Error + Send + Sync>;

/// Links the general channel to another service.
///
/// Its methods may be called at the same time, from several threads. What they
/// return is shown to the human, in their language.
pub trait Plugin: Send + Sync {
    /// Describes the plugin. This never changes.
    fn manifest(&self) -> Manifest;

    /// Checks that the service answers with these settings, and says what was done.
    ///
    /// # Errors
    ///
    /// Why it does not work.
    fn test(&self, host: &dyn Host) -> Result<String, BoxError>;

    /// Whether everything is ready, or what the human still has to do. Asked before
    /// each [`receive`](Self::receive).
    ///
    /// # Errors
    ///
    /// Any failure. This is tried again later.
    fn status(&self, host: &dyn Host) -> Result<PluginStatus, BoxError>;

    /// Waits for what the human writes from the service, for 30 seconds at most.
    /// Messages of anyone else must be left out.
    ///
    /// # Errors
    ///
    /// Any failure. This is tried again later.
    fn receive(&self, host: &dyn Host) -> Result<Vec<String>, BoxError>;

    /// Sends a message to the human. `author` is the colleague who wrote it, or
    /// `None` if it comes from the program. Only called once
    /// [ready](PluginStatus::On).
    ///
    /// # Errors
    ///
    /// Any failure. This is tried again later.
    fn send(&self, host: &dyn Host, author: Option<&str>, text: &str) -> Result<(), BoxError>;
}

/// What a plugin is, and all that it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Identifies the plugin, and what is kept for it.
    pub id: String,
    /// Shown to the human.
    pub name: String,
    /// What it is for, in a sentence.
    pub description: String,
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
    pub label: String,
    /// How to find it.
    pub help: String,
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
    fn post(&self, url: &str, body: &Value) -> Result<Answer, BoxError>;

    /// A value kept for the plugin, until its settings change.
    ///
    /// # Errors
    ///
    /// If it can't be read.
    fn load(&self, key: &str) -> Result<Option<String>, BoxError>;

    /// Keeps a value for the plugin.
    ///
    /// # Errors
    ///
    /// If it can't be saved, or the plugin was stopped meanwhile.
    fn save(&self, key: &str, value: &str) -> Result<(), BoxError>;
}

/// What a site answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The status of HTTP.
    pub status: u16,
    /// Null if it is not JSON.
    pub body: Value,
}
