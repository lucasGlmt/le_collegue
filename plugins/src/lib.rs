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

mod calendar;
mod github;
mod google;
mod i18n;
mod mail;
mod mcp;
mod network;
mod prometheus;
mod rich;
mod telegram;

use std::error::Error;
use std::fmt;
use std::time::Duration;

use protocol::{PluginStatus, SettingKind, Text};
use serde_json::Value;

pub use calendar::Calendar;
pub use github::Github;
pub use mail::{Mail, MailRequest, MailTrouble};
pub use mcp::Mcp;
pub use network::{Body, Network};
pub use prometheus::Prometheus;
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

/// Links colleagues to another service: it gives them [tools](Self::tools), or carries
/// their [conversations](Self::messenger) with the human.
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

    /// How it carries conversations, if it does.
    fn messenger(&self) -> Option<&dyn Messenger> {
        None
    }

    /// What it lets colleagues do. This reaches nothing, and only changes with what is
    /// kept for it.
    fn tools(&self, _host: &dyn Host) -> Vec<Tool> {
        Vec::new()
    }

    /// What it can look for, for colleagues to react to it. This never changes.
    fn signals(&self) -> Vec<Signal> {
        Vec::new()
    }

    /// Finds what happened since the last time, for one of its signals. `since` is the
    /// position returned then, `None` the first time.
    ///
    /// # Errors
    ///
    /// Any failure. This is tried again later, from the same position.
    fn look(&self, _host: &dyn Host, signal: &str, _since: Option<&str>) -> Result<News, Problem> {
        Err(Problem(Text::untranslated(format!(
            "unknown signal {signal}"
        ))))
    }

    /// Finds out whether the input of a tool makes sense, before the human is asked to
    /// approve it. This reaches nothing.
    ///
    /// # Errors
    ///
    /// Why it would fail, for the colleague.
    fn check(&self, _host: &dyn Host, _tool: &str, _input: &str) -> Result<(), Problem> {
        Ok(())
    }

    /// Runs one of its tools, and tells the colleague what happened.
    ///
    /// # Errors
    ///
    /// Why it failed.
    fn run(&self, _host: &dyn Host, tool: &str, _input: &str) -> Result<String, Problem> {
        Err(Problem(Text::untranslated(format!("unknown tool {tool}"))))
    }
}

/// Something that colleagues can do with a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    /// Unique among all that colleagues can do.
    pub name: String,
    /// What it does and what input it expects, written for them.
    pub description: String,
    /// Whether the human must approve each use.
    pub requires_approval: bool,
    /// The JSON schema of its input, unless the description says it all.
    pub input: Option<Value>,
}

/// Something that a plugin looks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    /// Unique among all that colleagues can follow.
    pub name: String,
    /// What it tells and when, written for them.
    pub description: String,
}

/// What a plugin finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct News {
    /// Where to look from next time.
    pub position: String,
    /// What happened, for colleagues. `None` if nothing did.
    pub text: Option<String>,
}

/// Carries conversations between the human and colleagues.
pub trait Messenger: Send + Sync {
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

    /// Asks the human to approve something, in a way that lets them reply at once. Returns
    /// what identifies this message, to [settle](Self::settle) it. Only called once
    /// [ready](PluginStatus::On).
    ///
    /// All that is asked must be shown, or no way to approve it be given.
    ///
    /// # Errors
    ///
    /// Any failure. This is tried again later.
    fn ask(&self, host: &dyn Host, approval: &Approval<'_>) -> Result<String, Problem>;

    /// Shows what became of what was [asked](Self::ask), which can't be replied to
    /// anymore. The message may have been deleted meanwhile: this is not an error.
    ///
    /// # Errors
    ///
    /// Any failure. This is tried again later.
    fn settle(&self, host: &dyn Host, message: &str, outcome: Outcome) -> Result<(), Problem>;

    /// Tells something to the human about a conversation, in the language that they use
    /// there. `thread` is the same as in [`Outgoing`].
    ///
    /// # Errors
    ///
    /// Any failure. This is tried again later.
    fn tell(&self, host: &dyn Host, text: &Text, thread: Option<&str>) -> Result<(), Problem>;

    /// Shows for about 5 seconds, or until the next message, that a colleague is
    /// writing. By default, this does nothing.
    ///
    /// # Errors
    ///
    /// Any failure. This is ignored, as nothing is lost.
    fn show_writing(&self, _host: &dyn Host) -> Result<(), Problem> {
        Ok(())
    }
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

/// What a colleague can't do without the human.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Approval<'a> {
    /// Identifies it, in 40 characters or a few more. It is given back with the reply.
    pub id: &'a str,
    /// The name of the colleague.
    pub author: &'a str,
    /// The name of what it wants to use.
    pub skill: &'a str,
    /// The account that this is for, if there are several.
    pub account: Option<&'a str>,
    /// The mission that this would change, in a few words.
    pub mission: Option<&'a str>,
    /// What it would do exactly.
    pub text: &'a str,
    /// As in [`Outgoing`].
    pub thread: &'a str,
}

/// What became of an [`Approval`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The human agreed, from anywhere.
    Approved,
    /// They refused.
    Denied,
    /// It does not wait for them anymore.
    Outdated,
}

/// What comes from the human.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    /// They write something.
    Message {
        /// What they say.
        text: String,
        /// The one of the message that they reply to, if it was private.
        thread: Option<String>,
    },
    /// They agree to an [`Approval`].
    Approved {
        /// Its id. Nothing says that it still waits for them.
        id: String,
    },
    /// They refuse it.
    Denied {
        /// Its id.
        id: String,
        /// Told to the colleague, in the language of the human.
        reason: String,
    },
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
    /// How the names of the sites end that can be reached to download something, when one of
    /// the `hosts` sends there. They get no header, so no secret. See [`Host::end`].
    pub downloads: Vec<String>,
    /// The setting that holds the address of one more site, chosen by the human. It may
    /// be private, and over HTTP.
    pub site: Option<String>,
    /// Whether it uses a mailbox, see [`Host::mail`]. Its settings are then `address`,
    /// `password`, `imap`, `smtp`, and `user` if it is not the address.
    pub mail: bool,
    /// Whether it is not known in advance what its tools do. Each account then has a name,
    /// and the human chooses which of its tools can be used, and how.
    pub has_choice: bool,
    /// What the human has to fill in.
    pub settings: Vec<Setting>,
    /// Sent with all its requests: names, and values where `{key}` stands for a setting.
    pub headers: Vec<(String, String)>,
    /// How its requests are signed for Google, if they are.
    pub google: Option<Google>,
}

/// Signs all requests of a plugin with a service account of Google.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Google {
    /// The setting that holds the key of the account, as JSON.
    pub key: String,
    /// What is asked for, as an address.
    pub scope: String,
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
    /// Whether it can be left out.
    pub is_optional: bool,
}

/// What a plugin can do outside.
pub trait Host {
    /// Same as [`post`](Self::post), to read something.
    ///
    /// # Errors
    ///
    /// The same ones.
    fn get(&self, url: &str) -> Result<Answer, Problem>;

    /// Sends JSON to one of the sites of the [`Manifest`]. `{key}` in the address
    /// is replaced by the value of this setting: this is the only way to use a
    /// secret. Addresses of the [`Manifest::site`] start with its key, as in
    /// `{url}/path`.
    ///
    /// # Errors
    ///
    /// If the address is not allowed, or nobody answers. Whatever the status, an
    /// answer is not an error.
    fn post(&self, url: &str, body: &Value) -> Result<Answer, Problem>;

    /// Same as [`post`](Self::post), to change only some values of what is there.
    ///
    /// # Errors
    ///
    /// The same ones.
    fn patch(&self, _url: &str, _body: &Value) -> Result<Answer, Problem> {
        Err(Problem(Text::untranslated("this is not supported")))
    }

    /// Same as [`post`](Self::post), with a form that holds a file.
    ///
    /// # Errors
    ///
    /// The same ones.
    fn upload(
        &self,
        url: &str,
        fields: &[(&str, &str)],
        file: &File<'_>,
    ) -> Result<Answer, Problem>;

    /// Sends something to one of the sites of the [`Manifest`], for protocols that need more
    /// than [`post`](Self::post).
    ///
    /// # Errors
    ///
    /// The same ones.
    fn exchange(&self, _request: &Request<'_>) -> Result<Reply, Problem> {
        Err(Problem(Text::untranslated("this is not supported")))
    }

    /// Same as [`get`](Self::get), to read a long text that may be kept on another site, see
    /// [`Manifest::downloads`]. The body is then this text, without its start if it has more
    /// bytes than `size`.
    ///
    /// # Errors
    ///
    /// The same ones.
    fn end(&self, _url: &str, _size: usize) -> Result<Answer, Problem> {
        Err(Problem(Text::untranslated("this is not supported")))
    }

    /// What the human wrote in a setting, unless it is a secret.
    fn value(&self, _key: &str) -> Option<String> {
        None
    }

    /// The content of a file of the workspace of colleagues, `None` if it can't be read.
    fn file(&self, path: &str) -> Option<Vec<u8>>;

    /// The address of the account that signs requests, see [`Manifest::google`].
    ///
    /// # Errors
    ///
    /// If there is none, or its key is invalid.
    fn account(&self) -> Result<String, Problem>;

    /// Uses the mailbox of the settings, see [`Manifest::mail`].
    ///
    /// # Errors
    ///
    /// If there is none, or this fails.
    fn mail(&self, _request: MailRequest<'_>) -> Result<String, Problem> {
        Err(Problem(Text::untranslated("there is no mailbox")))
    }

    /// The mails received since a position, `None` the first time.
    ///
    /// # Errors
    ///
    /// The same ones.
    fn new_mails(&self, _since: Option<&str>) -> Result<News, Problem> {
        Err(Problem(Text::untranslated("there is no mailbox")))
    }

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

/// What is sent to a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File<'a> {
    /// The field of the form that holds it.
    pub field: &'static str,
    /// Its name.
    pub name: &'a str,
    /// What it is, such as `image/png`.
    pub kind: &'static str,
    /// What it holds.
    pub content: Vec<u8>,
}

/// Something precise to send to a site.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// As in [`Host::post`]. It can also be the [`Manifest::site`] alone.
    pub url: &'a str,
    /// Sent besides those of the [`Manifest`].
    pub headers: &'a [(&'a str, &'a str)],
    /// Sent as JSON. Without any, this is a request to delete.
    pub body: Option<&'a Value>,
    /// How long to wait for the whole answer.
    pub timeout: Duration,
}

/// What a site answers to a [`Request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// The status of HTTP.
    pub status: u16,
    /// What JSON-RPC answers, even if it comes as events. Null if there is none.
    pub body: Value,
    /// The session of MCP that was opened, if there is one.
    pub session: Option<String>,
}

/// What a site answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The status of HTTP.
    pub status: u16,
    /// Null if it is not JSON.
    pub body: Value,
}
