//! Skills to read and send mails.
//!
//! | Skill | Approval |
//! |---|---|
//! | `list_mails` | no |
//! | `read_mail` | no |
//! | `send_mail` | yes |
//!
//! Reading changes nothing in the mailbox: mails stay unread. Anyone can write
//! to a mailbox, and so try to give orders to an agent. This is why sending
//! needs an approval, whose request shows all the recipients and the text.
//!
//! Connections are always encrypted.

#[cfg(test)]
mod fake;
mod read;
mod send;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use engine::{BoxError, Skill, Watch};
use lettre::Address;

/// For each exchange with a server.
const TIMEOUT: Duration = Duration::from_secs(30);

/// A mail account, on any provider supporting IMAP and SMTP.
#[derive(Clone, PartialEq, Eq)]
pub struct Account {
    /// The address that mails are sent from.
    pub address: String,
    /// What to log in with: usually the address.
    pub user: String,
    /// The password of the user.
    pub password: String,
    /// The IMAP server: `host` or `host:port`, 993 by default. TLS is used from
    /// the start.
    pub imap: String,
    /// The SMTP server: `host` or `host:port`, 465 by default. TLS is used from
    /// the start on this port, and required through STARTTLS on others.
    pub smtp: String,
}

/// Leaves the password out.
impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account")
            .field("address", &self.address)
            .field("user", &self.user)
            .field("imap", &self.imap)
            .field("smtp", &self.smtp)
            .finish_non_exhaustive()
    }
}

/// Access to the mails of an [`Account`].
#[derive(Clone)]
pub struct Mail(Arc<Access>);

struct Access {
    address: Address,
    user: String,
    password: String,
    imap: Server,
    smtp: Server,
    /// Only false in tests, on this machine.
    encrypted: bool,
}

struct Server {
    host: String,
    port: u16,
}

impl Mail {
    /// Checks the settings, without connecting.
    ///
    /// # Errors
    ///
    /// If the address or a server is invalid.
    pub fn new(account: Account) -> Result<Self, BoxError> {
        Self::with_encryption(account, true)
    }

    fn with_encryption(account: Account, encrypted: bool) -> Result<Self, BoxError> {
        Ok(Self(Arc::new(Access {
            address: address(&account.address)?,
            user: account.user,
            password: account.password,
            imap: Server::parse(&account.imap, 993)?,
            smtp: Server::parse(&account.smtp, 465)?,
            encrypted,
        })))
    }

    /// Tells when mails arrive.
    pub fn watch(&self) -> Arc<dyn Watch> {
        Arc::new(read::NewMail(self.clone()))
    }

    /// The skills using this account.
    pub fn skills(&self) -> Vec<Box<dyn Skill>> {
        vec![
            Box::new(read::ListMails(self.clone())),
            Box::new(read::ReadMail(self.clone())),
            Box::new(send::SendMail(self.clone())),
        ]
    }
}

impl Server {
    fn parse(server: &str, default_port: u16) -> Result<Self, BoxError> {
        let invalid = || format!("{server:?} is not a server such as mail.example.com:993");
        let (host, port) = match server.trim().split_once(':') {
            Some((host, port)) => (host, port.parse().map_err(|_| invalid())?),
            None => (server.trim(), default_port),
        };
        if host.is_empty() || host.contains(|c: char| c == '/' || c == ':' || c.is_whitespace()) {
            return Err(invalid().into());
        }
        Ok(Self {
            host: host.into(),
            port,
        })
    }
}

fn address(text: &str) -> Result<Address, BoxError> {
    let text = text.trim();
    text.parse()
        .map_err(|_| format!("{text:?} is not an address such as ada@example.com").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> Account {
        Account {
            address: "ada@example.com".into(),
            user: "ada".into(),
            password: "hunter2".into(),
            imap: "imap.example.com".into(),
            smtp: "smtp.example.com:587".into(),
        }
    }

    #[test]
    fn only_sending_needs_an_approval() {
        let list: Vec<_> = Mail::new(account())
            .unwrap()
            .skills()
            .iter()
            .map(|skill| (skill.name().to_owned(), skill.requires_approval()))
            .collect();
        assert_eq!(
            list,
            [
                ("list_mails".into(), false),
                ("read_mail".into(), false),
                ("send_mail".into(), true),
            ]
        );
    }

    #[test]
    fn servers_have_a_default_port() {
        let mail = Mail::new(account()).unwrap();
        assert_eq!(mail.0.imap.port, 993);
        assert_eq!(mail.0.smtp.port, 587);
        assert_eq!(mail.0.smtp.host, "smtp.example.com");
    }

    #[test]
    fn invalid_settings_are_refused() {
        for server in ["", ":993", "a.com:x", "imaps://a.com", "a b"] {
            let imap = server.into();
            assert!(
                Mail::new(Account { imap, ..account() }).is_err(),
                "{server}"
            );
        }
        let address = "ada".into();
        assert!(
            Mail::new(Account {
                address,
                ..account()
            })
            .is_err()
        );
    }

    #[test]
    fn password_is_never_displayed() {
        assert!(!format!("{:?}", account()).contains("hunter2"));
    }
}
