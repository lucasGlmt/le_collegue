//! Sends mails with SMTP.

use engine::BoxError;
use lettre::message::header::ContentType;
use lettre::message::{Mailbox, Message};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Address, SmtpTransport, Transport};
use uuid::Uuid;

use super::read::{MailId, Thread};
use super::{Mail, TIMEOUT, Trouble, address};

const MAX_RECIPIENTS: usize = 10;

/// A mail as written by an agent.
#[derive(Debug, PartialEq)]
struct Draft {
    to: Vec<Address>,
    cc: Vec<Address>,
    subject: String,
    reply_to: Option<MailId>,
    text: String,
}

impl Draft {
    /// Everything is written in the input, as this is what the human approves.
    fn parse(input: &str) -> Result<Self, BoxError> {
        let input = input.replace("\r\n", "\n");
        let (headers, text) = input
            .trim_start()
            .split_once("\n\n")
            .ok_or("an empty line is needed between the headers and the text")?;

        let (mut to, mut cc, mut subject, mut reply_to) = (None, None, None, None);
        for line in headers.lines() {
            let (name, value) = line
                .split_once(':')
                .ok_or_else(|| format!("{line:?} is not a header such as \"To: ...\""))?;
            let value = value.trim();
            // A header written twice could hide a recipient.
            let twice = match name.trim().to_lowercase().as_str() {
                "to" => to.replace(addresses(value)?).is_some(),
                "cc" => cc.replace(addresses(value)?).is_some(),
                "subject" => subject.replace(value.to_owned()).is_some(),
                "reply to mail" => reply_to.replace(MailId::parse(value)?).is_some(),
                _ => return Err(format!("unknown header {name:?}").into()),
            };
            if twice {
                return Err(format!("the header {name:?} is written twice").into());
            }
        }

        let draft = Self {
            to: to.unwrap_or_default(),
            cc: cc.unwrap_or_default(),
            subject: subject.unwrap_or_default(),
            reply_to,
            text: text.trim().to_owned(),
        };
        if draft.to.is_empty() || draft.subject.is_empty() || draft.text.is_empty() {
            return Err("a mail needs a recipient, a subject and a text".into());
        }
        if draft.to.len() + draft.cc.len() > MAX_RECIPIENTS {
            return Err(format!("there are more than {MAX_RECIPIENTS} recipients").into());
        }
        Ok(draft)
    }

    fn into_message(self, from: Address, thread: Option<Thread>) -> Result<Message, BoxError> {
        // By default, it would reveal the name of this machine.
        let id = format!("<{}@{}>", Uuid::new_v4(), from.domain());
        let mut message = Message::builder()
            .from(Mailbox::new(None, from))
            .message_id(Some(id))
            .subject(self.subject)
            .header(ContentType::TEXT_PLAIN);
        for to in self.to {
            message = message.to(Mailbox::new(None, to));
        }
        for cc in self.cc {
            message = message.cc(Mailbox::new(None, cc));
        }
        if let Some(thread) = thread {
            message = message
                .in_reply_to(thread.in_reply_to)
                .references(thread.references);
        }
        Ok(message.body(self.text)?)
    }
}

fn addresses(list: &str) -> Result<Vec<Address>, BoxError> {
    let addresses: Result<_, Trouble> = list.split(',').map(address).collect();
    Ok(addresses?)
}

impl Mail {
    /// Finds out whether a mail can be sent, without connecting. See [`send`](Self::send).
    ///
    /// # Errors
    ///
    /// What is wrong in it.
    pub fn check_draft(input: &str) -> Result<(), BoxError> {
        Draft::parse(input).map(drop)
    }

    /// Sends a mail: headers, an empty line, then its text. The headers are `To`, `Cc`,
    /// `Subject`, and `Reply to mail` with the id of a mail.
    ///
    /// # Errors
    ///
    /// If something is wrong in it, or it can't be sent.
    pub fn send(&self, input: &str) -> Result<(), BoxError> {
        let draft = Draft::parse(input)?;
        let thread = match draft.reply_to {
            Some(id) => self.thread(id)?,
            None => None,
        };
        let message = draft.into_message(self.address.clone(), thread)?;
        self.transport()?.send(&message)?;
        Ok(())
    }

    /// Logs in to the server that sends mails.
    pub(super) fn check_sending(&self) -> Result<(), Trouble> {
        let host = || self.smtp.host.clone();
        let tested = self.transport().and_then(|smtp| smtp.test_connection());
        match tested {
            Ok(true) => Ok(()),
            Ok(false) => Err(Trouble::Unreachable {
                host: host(),
                reason: "it does not answer".into(),
            }),
            Err(error) if error.is_permanent() => Err(Trouble::Refused {
                host: host(),
                reason: error.to_string(),
            }),
            Err(error) => Err(Trouble::Unreachable {
                host: host(),
                reason: error.to_string(),
            }),
        }
    }

    fn transport(&self) -> Result<SmtpTransport, lettre::transport::smtp::Error> {
        let host = &self.smtp.host;
        let builder = match self.smtp.port {
            _ if !self.encrypted => SmtpTransport::builder_dangerous(host),
            465 => SmtpTransport::relay(host)?,
            // Fails if the server does not support it.
            _ => SmtpTransport::starttls_relay(host)?,
        };
        Ok(builder
            .port(self.smtp.port)
            .credentials(Credentials::new(self.user.clone(), self.password.clone()))
            .timeout(Some(TIMEOUT))
            .build())
    }
}

#[cfg(test)]
mod tests {
    use super::super::Account;
    use super::super::fake::{Fake, plain_server};
    use super::*;

    const SIMPLE: &str = "To: bob@example.com\nSubject: Hi\n\nHello";

    #[test]
    fn mail_is_sent_to_all_recipients() {
        let fake = Fake::new(vec![]);
        let input = "To: bob@example.com, carl@example.com\ncc: dan@example.com\n\
                     Subject: Été\n\nBonjour,\n\n.\nAda\n";
        assert_eq!(fake.run("send_mail", input).unwrap(), "mail sent");

        let lines = fake.smtp_lines();
        let recipients: Vec<_> = lines
            .iter()
            .filter_map(|line| line.strip_prefix("RCPT TO:"))
            .collect();
        assert_eq!(
            recipients,
            [
                "<bob@example.com>",
                "<carl@example.com>",
                "<dan@example.com>"
            ]
        );
        let has = |line: &str| lines.iter().any(|sent| sent == line);
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("MAIL FROM:<ada@example.com>"))
        );
        assert!(has("From: ada@example.com"), "{lines:?}");
        assert!(has("Cc: dan@example.com"), "{lines:?}");
        // A dot alone would end the mail.
        assert!(has("Bonjour,") && has("..") && has("Ada"), "{lines:?}");
        assert!(fake.imap_commands().is_empty());
    }

    #[test]
    fn reply_refers_to_the_original() {
        let original = b"Message-ID: <2@x>\r\nReferences: <0@x> <1@x>\r\n\r\nHello".to_vec();
        let fake = Fake::new(vec![(5, original)]);
        let input = "To: bob@example.com\nSubject: Re: Hi\nReply to mail: 17-5\n\nYes";
        fake.run("send_mail", input).unwrap();

        let lines = fake.smtp_lines();
        for line in ["In-Reply-To: <2@x>", "References: <0@x> <1@x> <2@x>"] {
            assert!(lines.iter().any(|sent| sent == line), "{lines:?}");
        }
    }

    #[test]
    fn nothing_is_sent_if_something_is_wrong() {
        let fake = Fake::new(vec![]);
        for input in [
            "",
            "Hello",
            "To: bob@example.com\nSubject: Hi",
            "To: bob@example.com\nSubject: Hi\n\n ",
            "To: bob@example.com\n\nHello",
            "Subject: Hi\n\nHello",
            "To: bob\nSubject: Hi\n\nHello",
            "To: Bob <bob@example.com>\nSubject: Hi\n\nHello",
            "To: a@b.c\nTo: d@e.f\nSubject: Hi\n\nHello",
            "To: a@b.c\nBcc: d@e.f\nSubject: Hi\n\nHello",
            "To: a@b.c\nSubject: Hi\nReply to mail: 17-9\n\nHello",
        ] {
            assert!(fake.run("send_mail", input).is_err(), "{input:?}");
        }
        let many = ["a@b.c"; MAX_RECIPIENTS + 1].join(",");
        assert!(Draft::parse(&format!("To: {many}\nSubject: Hi\n\nHello")).is_err());
        assert!(fake.smtp_lines().is_empty());
    }

    #[test]
    fn headers_cannot_be_added_through_another_one() {
        let fake = Fake::new(vec![]);
        let input = "To: bob@example.com\nSubject: Hi\rBcc: evil@example.com\n\nHello";
        let _ = fake.run("send_mail", input);
        let lines = fake.smtp_lines().join("\n");
        assert!(
            !lines.contains("\rBcc") && !lines.contains("\nBcc"),
            "{lines}"
        );
        assert!(!lines.contains("RCPT TO:<evil"), "{lines}");
    }

    #[test]
    fn refused_recipient_is_an_error() {
        let fake = Fake::new(vec![]);
        let input = "To: unknown@example.com\nSubject: Hi\n\nHello";
        let error = fake.run("send_mail", input).unwrap_err();
        assert!(error.contains("no such user"), "{error}");
        assert!(!fake.smtp_lines().contains(&"DATA".to_owned()));
    }

    #[test]
    fn password_is_not_sent_without_encryption() {
        let (port, received) = plain_server();
        let mail = Mail::new(Account {
            address: "ada@example.com".into(),
            user: "ada".into(),
            password: "hunter2".into(),
            imap: format!("localhost:{port}"),
            smtp: format!("localhost:{port}"),
        })
        .unwrap();
        assert!(mail.check().is_err() && mail.check_sending().is_err());
        assert!(mail.list("").is_err() && mail.read("17-1").is_err());
        assert!(mail.send(SIMPLE).is_err());

        let received = received.lock().unwrap();
        assert!(!received.is_empty());
        let received = String::from_utf8_lossy(&received);
        assert!(
            !received.contains("LOGIN") && !received.contains("AUTH"),
            "{received}"
        );
    }
}
