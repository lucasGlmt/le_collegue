//! Reads and sends mails.
//!
//! Reading changes nothing in the mailbox: mails stay unread. Connections are always
//! encrypted.

#[cfg(test)]
mod fake;
mod read;
mod send;

use std::fmt;
use std::time::Duration;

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

/// Why an [`Account`] can't be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// This is not an address.
    Address(String),
    /// This is not a server.
    Server(String),
    /// Nobody answers there, or not as expected.
    Unreachable {
        /// The name of the server.
        host: String,
        /// The details.
        reason: String,
    },
    /// The user or the password is wrong.
    Refused {
        /// The name of the server.
        host: String,
        /// What it says.
        reason: String,
    },
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Address(text) => write!(f, "{text:?} is not an address such as ada@example.com"),
            Self::Server(text) => {
                write!(f, "{text:?} is not a server such as mail.example.com:993")
            }
            Self::Unreachable { host, reason } => write!(f, "can't connect to {host}: {reason}"),
            Self::Refused { host, reason } => write!(f, "can't log in to {host}: {reason}"),
        }
    }
}

impl std::error::Error for Trouble {}

/// Access to the mails of an [`Account`].
pub struct Mail {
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
    pub fn new(account: Account) -> Result<Self, Trouble> {
        Self::with_encryption(account, true)
    }

    fn with_encryption(account: Account, encrypted: bool) -> Result<Self, Trouble> {
        Ok(Self {
            address: address(&account.address)?,
            user: account.user,
            password: account.password,
            imap: Server::parse(&account.imap, 993)?,
            smtp: Server::parse(&account.smtp, 465)?,
            encrypted,
        })
    }

    /// Connects to both servers, without reading nor sending anything.
    ///
    /// # Errors
    ///
    /// The first one that can't be used.
    pub fn check(&self) -> Result<(), Trouble> {
        // It is closed at once: there is nothing to lose.
        let _ = self.log_in()?.logout();
        self.check_sending()
    }
}

impl Server {
    fn parse(server: &str, default_port: u16) -> Result<Self, Trouble> {
        let invalid = || Trouble::Server(server.into());
        let (host, port) = match server.trim().split_once(':') {
            Some((host, port)) => (host, port.parse().map_err(|_| invalid())?),
            None => (server.trim(), default_port),
        };
        if host.is_empty() || host.contains(|c: char| c == '/' || c == ':' || c.is_whitespace()) {
            return Err(invalid());
        }
        Ok(Self {
            host: host.into(),
            port,
        })
    }
}

fn address(text: &str) -> Result<Address, Trouble> {
    let text = text.trim();
    text.parse().map_err(|_| Trouble::Address(text.into()))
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
    fn servers_have_a_default_port() {
        let mail = Mail::new(account()).unwrap();
        assert_eq!(mail.imap.port, 993);
        assert_eq!(mail.smtp.port, 587);
        assert_eq!(mail.smtp.host, "smtp.example.com");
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

    #[test]
    fn both_servers_are_checked() {
        let check = |change: fn(&mut Mail)| {
            let mut fake = fake::Fake::new(vec![]);
            change(&mut fake.mail);
            let checked = fake.mail.check();
            let sent = fake.smtp_lines();
            assert!(
                sent.iter().all(|line| !line.starts_with("MAIL")),
                "{sent:?}"
            );
            checked
        };
        check(|_| {}).unwrap();
        let refused = check(|mail| mail.password = "wrong".into());
        assert!(
            matches!(refused, Err(Trouble::Refused { .. })),
            "{refused:?}"
        );
        for change in [(|mail| mail.imap.port = 1) as fn(&mut Mail), |mail| {
            mail.smtp.port = 1
        }] {
            let unreachable = check(change);
            assert!(matches!(unreachable, Err(Trouble::Unreachable { .. })));
        }
    }
}
