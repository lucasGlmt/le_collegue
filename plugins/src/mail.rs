//! Reads and sends mails. The [`Host`] speaks to the servers.
//!
//! Anyone can write to a mailbox, and so try to give orders to colleagues. This is why
//! sending needs an approval, whose request shows all the recipients and the text.

use protocol::{SettingKind, Text};

use crate::i18n::{problem, text};
use crate::{Host, Manifest, News, Plugin, Problem, Setting, Signal, Tool};

const LIST: &str = "list_mails";
const READ: &str = "read_mail";
const SEND: &str = "send_mail";
const NEW: &str = "new_mail";

/// What is asked to a mailbox. The inputs are those of the [tools](Plugin::tools).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MailRequest<'a> {
    /// Log in, and give the address.
    Check,
    /// List mails.
    List(&'a str),
    /// Read a mail.
    Read(&'a str),
    /// Find out whether a mail can be sent, without connecting.
    CheckDraft(&'a str),
    /// Send a mail.
    Send(&'a str),
}

/// Why the settings of a mailbox can't be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailTrouble {
    /// This is not an address.
    Address(String),
    /// This is not a server.
    Server(String),
    /// This server does not answer.
    Unreachable(String),
    /// This server refuses the user or the password.
    Refused(String),
}

impl MailTrouble {
    /// Explains it to the human.
    pub fn explain(&self) -> Problem {
        match self {
            Self::Address(text) => problem!("mail-error-address", text = text.as_str()),
            Self::Server(text) => problem!("mail-error-server", text = text.as_str()),
            Self::Unreachable(host) => problem!("error-no-answer", host = host.as_str()),
            Self::Refused(host) => problem!("mail-error-refused", host = host.as_str()),
        }
    }
}

/// Gives a mailbox to colleagues.
pub struct Mail;

fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: LIST.into(),
            description: "Lists received mails, oldest first, without their text. The input \
                              is the id of the last mail you know, to list only the newer ones: \
                              keep it in your notes. An empty input lists the 12 latest mails."
                .into(),
            requires_approval: false,
            input: None,
        },
        Tool {
            name: READ.into(),
            description: "Reads a mail, which stays unread for the human. The input is its \
                              id. Long mails are read in parts: to read the next \
                              one, the input is the id again, then on a second line the character \
                              that the output says to continue from."
                .into(),
            requires_approval: false,
            input: None,
        },
        Tool {
            name: SEND.into(),
            description: "Sends a mail. The input is made of headers, one per line, then an \
                              empty line, then the text, without any formatting. Headers: \"To:\" \
                              and optionally \"Cc:\", with addresses separated by commas; \
                              \"Subject:\"; and to answer a mail, \"Reply to mail:\" with its id."
                .into(),
            requires_approval: true,
            input: None,
        },
    ]
}

impl Plugin for Mail {
    fn manifest(&self) -> Manifest {
        let setting = |key: &str, label, help, kind| Setting {
            key: key.into(),
            label,
            help,
            kind,
            is_optional: key == "user",
        };
        let (shown, secret) = (SettingKind::Text, SettingKind::Secret);
        Manifest {
            id: "mail".into(),
            name: "E-mail".into(),
            description: text!("mail-description"),
            hosts: Vec::new(),
            downloads: Vec::new(),
            site: None,
            mail: true,
            has_choice: false,
            settings: vec![
                setting(
                    "address",
                    text!("mail-address"),
                    text!("mail-address-help"),
                    shown,
                ),
                setting(
                    "password",
                    text!("mail-password"),
                    text!("mail-password-help"),
                    secret,
                ),
                setting("imap", text!("mail-imap"), text!("mail-imap-help"), shown),
                setting("smtp", text!("mail-smtp"), text!("mail-smtp-help"), shown),
                setting("user", text!("mail-user"), text!("mail-user-help"), shown),
            ],
            headers: Vec::new(),
            google: None,
        }
    }

    fn test(&self, host: &dyn Host) -> Result<Text, Problem> {
        let address = host.mail(MailRequest::Check)?;
        Ok(text!("mail-ready", address = address.as_str()))
    }

    fn tools(&self, _: &dyn Host) -> Vec<Tool> {
        tools()
    }

    fn signals(&self) -> Vec<Signal> {
        vec![Signal {
            name: NEW.into(),
            description: "A mail has just been received, whoever sent it. It is given as \
                          list_mails does, without its text."
                .into(),
        }]
    }

    fn look(&self, host: &dyn Host, signal: &str, since: Option<&str>) -> Result<News, Problem> {
        match signal {
            NEW => host.new_mails(since),
            _ => Err(Problem(Text::untranslated("unknown signal"))),
        }
    }

    fn check(&self, host: &dyn Host, tool: &str, input: &str) -> Result<(), Problem> {
        match tool {
            SEND => host.mail(MailRequest::CheckDraft(input)).map(drop),
            _ => Ok(()),
        }
    }

    fn run(&self, host: &dyn Host, tool: &str, input: &str) -> Result<String, Problem> {
        host.mail(match tool {
            LIST => MailRequest::List(input),
            READ => MailRequest::Read(input),
            SEND => MailRequest::Send(input),
            _ => return Err(Problem(Text::untranslated("unknown tool"))),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sending_needs_an_approval() {
        let tools = tools();
        let risky = tools.iter().filter(|tool| tool.requires_approval);
        let risky: Vec<_> = risky.map(|tool| tool.name.as_str()).collect();
        assert_eq!((tools.len(), risky), (3, vec![SEND]));
    }

    #[test]
    fn only_the_user_is_optional() {
        let settings = Mail.manifest().settings;
        let optional = settings.iter().filter(|setting| setting.is_optional);
        let optional: Vec<_> = optional.map(|setting| setting.key.as_str()).collect();
        assert_eq!(optional, ["user"]);
    }
}
