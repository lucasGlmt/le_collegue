//! Reads mails with IMAP.

use std::fmt;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;

use engine::{BoxError, News, Skill, Watch};
use imap::types::{Fetch, Flag};
use imap::{Client, Session};
use mail_parser::{AddressList, MessageParser, MessageRef, PartKind};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::json;
use url::Url;

use super::{Access, Mail, Server, TIMEOUT};
use crate::html;
use crate::text::{part, split_start};

const FOLDER: &str = "INBOX";
/// Mails listed at once, so that brains don't cut the list.
const MAX_LISTED: usize = 12;
/// What is read of a mail, in bytes. Its text usually comes before attachments.
const MAX_SIZE: usize = 2 * 1024 * 1024;

/// What summaries are made from.
const SUMMARY: &str = "(UID FLAGS INTERNALDATE BODY.PEEK[HEADER])";

/// Identifies a mail for as long as the server does not renumber them, which
/// it tells by changing `validity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MailId {
    validity: u32,
    uid: u32,
}

impl MailId {
    pub(super) fn parse(id: &str) -> Result<Self, BoxError> {
        id.trim()
            .split_once('-')
            .and_then(|(validity, uid)| {
                Some(Self {
                    validity: validity.parse().ok()?,
                    uid: uid.parse().ok()?,
                })
            })
            .ok_or_else(|| format!("{id:?} is not the id of a mail: see list_mails").into())
    }
}

impl fmt::Display for MailId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.validity, self.uid)
    }
}

/// What replies must refer to, so that they are shown with the original.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Thread {
    pub(super) in_reply_to: String,
    pub(super) references: String,
}

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

/// The inbox, open for reading only.
struct Inbox {
    session: Session<Box<dyn Stream>>,
    validity: u32,
    len: u32,
}

impl Access {
    /// Runs `read` on the inbox, then disconnects.
    fn inbox<T>(
        &self,
        read: impl FnOnce(&mut Inbox) -> Result<T, BoxError>,
    ) -> Result<T, BoxError> {
        let stream = connect(&self.imap, self.encrypted)
            .map_err(|error| format!("can't connect to {}: {error}", self.imap.host))?;
        let mut client = Client::new(stream);
        client.read_greeting()?;
        let mut session = client
            .login(&self.user, &self.password)
            .map_err(|(error, _)| format!("can't log in to the mailbox: {error}"))?;

        // Unlike SELECT, it can't change anything.
        let folder = session.examine(FOLDER)?;
        let mut inbox = Inbox {
            session,
            validity: folder.uid_validity.unwrap_or_default(),
            len: folder.exists,
        };
        let result = read(&mut inbox);
        // Everything is already read.
        let _ = inbox.session.logout();
        result
    }

    /// The mails received after this one, and the last of them. Without any, only
    /// finds the last mail.
    fn news(&self, after: Option<MailId>) -> Result<(MailId, Option<String>), BoxError> {
        self.inbox(|inbox| {
            // Mails that were renumbered can't be told from new ones.
            let Some(after) = after.filter(|id| id.validity == inbox.validity) else {
                // `*` is the last mail.
                let found = match inbox.len {
                    0 => None,
                    _ => {
                        let found = inbox.session.uid_search(format!("UID {}:*", u32::MAX))?;
                        found.into_iter().max()
                    }
                };
                return Ok((inbox.id(found.unwrap_or(0)), None));
            };
            let (uids, _) = inbox.newer(after)?;
            let Some(last) = uids.last() else {
                return Ok((after, None));
            };
            let lines = inbox.summaries(&uids)?;
            Ok((inbox.id(*last), Some(lines.join("\n"))))
        })
    }

    fn list(&self, after: Option<MailId>) -> Result<String, BoxError> {
        self.inbox(|inbox| {
            let (mut lines, note) = match after {
                Some(after) => {
                    inbox.check(after)?;
                    let (uids, more) = inbox.newer(after)?;
                    let Some(last) = uids.last() else {
                        return Ok("(no new mail)".into());
                    };
                    let note = more.then(|| {
                        let last = inbox.id(*last);
                        format!("[there are more: list those after {last}]")
                    });
                    (inbox.summaries(&uids)?, note)
                }
                None if inbox.len == 0 => {
                    let start = inbox.id(0);
                    return Ok(format!(
                        "(no mail yet: next time, list those after {start})"
                    ));
                }
                None => {
                    let first = inbox.len.saturating_sub(MAX_LISTED as u32) + 1;
                    let note = (first > 1).then(|| "[older mails are not listed]".into());
                    let fetches = inbox.session.fetch(format!("{first}:*"), SUMMARY)?;
                    (inbox.summarize(fetches.iter()), note)
                }
            };

            lines.extend(note);
            Ok(lines.join("\n"))
        })
    }

    fn read(&self, id: MailId, start: usize) -> Result<String, BoxError> {
        self.inbox(|inbox| {
            let query = format!("(UID RFC822.SIZE INTERNALDATE BODY.PEEK[]<0.{MAX_SIZE}>)");
            inbox.fetch(id, &query, |fetch| {
                let raw = fetch.body()?;
                let mail = MessageParser::new().parse(raw)?;
                let mut text = describe(mail.root(), &received_at(fetch));
                if fetch.size.is_some_and(|size| size as usize > raw.len()) {
                    text.push_str("\n[this mail is big: only its beginning was read]");
                }
                Some(part(&text, start))
            })
        })
    }

    /// What a reply to this mail must refer to. `None` if the mail has no
    /// identifier.
    pub(super) fn thread(&self, id: MailId) -> Result<Option<Thread>, BoxError> {
        self.inbox(|inbox| {
            inbox.fetch(id, "(UID BODY.PEEK[HEADER])", |fetch| {
                let mail = MessageParser::new().parse(fetch.header()?)?;
                let headers = mail.root().headers();
                let brackets = |id: &str| format!("<{}>", one_line(id));
                let id = headers.message_id().map(brackets);
                Some(id.map(|id| {
                    let mut references: Vec<String> = headers
                        .references()
                        .into_iter()
                        .flat_map(|list| list.iter())
                        .map(brackets)
                        .collect();
                    references.push(id.clone());
                    Thread {
                        in_reply_to: id,
                        references: references.join(" "),
                    }
                }))
            })
        })
    }
}

impl Inbox {
    fn id(&self, uid: u32) -> MailId {
        MailId {
            validity: self.validity,
            uid,
        }
    }

    fn check(&self, id: MailId) -> Result<(), BoxError> {
        if id.validity == self.validity {
            return Ok(());
        }
        Err("ids have changed since this one was given: list the latest mails again".into())
    }

    /// The oldest mails received after this one, and whether there are more.
    fn newer(&mut self, after: MailId) -> Result<(Vec<u32>, bool), BoxError> {
        let next = after.uid.saturating_add(1);
        let found = self.session.uid_search(format!("UID {next}:*"))?;
        // `*` is the last mail, even if it is before `next`.
        let mut uids: Vec<u32> = found.into_iter().filter(|uid| *uid >= next).collect();
        uids.sort_unstable();
        let more = uids.len() > MAX_LISTED;
        uids.truncate(MAX_LISTED);
        Ok((uids, more))
    }

    fn summaries(&mut self, uids: &[u32]) -> Result<Vec<String>, BoxError> {
        let set: Vec<_> = uids.iter().map(u32::to_string).collect();
        let fetches = self.session.uid_fetch(set.join(","), SUMMARY)?;
        Ok(self.summarize(fetches.iter()))
    }

    /// Describes mails on a line each, oldest first.
    fn summarize<'a>(&self, fetches: impl Iterator<Item = &'a Fetch<'a>>) -> Vec<String> {
        let mut mails: Vec<_> = fetches
            .filter_map(|fetch| Some((fetch.uid?, fetch.header()?, fetch)))
            .collect();
        mails.sort_unstable_by_key(|(uid, ..)| *uid);
        mails
            .into_iter()
            .map(|(uid, header, fetch)| summary(self.id(uid), header, fetch))
            .collect()
    }

    /// Fetches a single mail and reads it with `read`.
    fn fetch<T>(
        &mut self,
        id: MailId,
        query: &str,
        read: impl FnOnce(&Fetch<'_>) -> Option<T>,
    ) -> Result<T, BoxError> {
        self.check(id)?;
        let fetches = self.session.uid_fetch(id.uid.to_string(), query)?;
        let fetch = fetches
            .iter()
            .find(|fetch| fetch.uid == Some(id.uid))
            .ok_or_else(|| format!("there is no mail {id}: it may have been moved or deleted"))?;
        read(fetch).ok_or_else(|| "this mail can't be read".into())
    }
}

fn connect(server: &Server, encrypted: bool) -> Result<Box<dyn Stream>, BoxError> {
    let mut last_error = None;
    let mut stream = None;
    for address in (server.host.as_str(), server.port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, TIMEOUT) {
            Ok(connected) => {
                stream = Some(connected);
                break;
            }
            Err(error) => last_error = Some(error),
        }
    }
    let stream = match (stream, last_error) {
        (Some(stream), _) => stream,
        (None, Some(error)) => return Err(error.into()),
        (None, None) => return Err("it has no address".into()),
    };
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    if !encrypted {
        return Ok(Box::new(stream));
    }

    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(server.host.clone())?;
    let connection = ClientConnection::new(Arc::new(config), name)?;
    Ok(Box::new(StreamOwned::new(connection, stream)))
}

/// Describes a mail on one line of JSON, so that its sender can't make up
/// others.
fn summary(id: MailId, header: &[u8], fetch: &Fetch<'_>) -> String {
    let mail = MessageParser::new().parse(header);
    let headers = mail.as_ref().map(|mail| mail.root().headers());
    let sender = headers
        .and_then(|headers| headers.from()?.first())
        .map(|from| display(from.name(), from.address()));
    let subject = headers.and_then(|headers| headers.subject());

    json!({
        "id": id.to_string(),
        "received_at": received_at(fetch),
        "from": sender.unwrap_or_default(),
        "subject": cut(&one_line(subject.unwrap_or_default()), 80),
        "unread": !fetch.flags().contains(&Flag::Seen),
    })
    .to_string()
}

/// When the server received the mail. Unlike the date written in it, it can't
/// be chosen by the sender.
fn received_at(fetch: &Fetch<'_>) -> String {
    fetch
        .internal_date()
        .map(|date| date.to_string())
        .unwrap_or_default()
}

/// The headers that matter, then the text.
fn describe(mail: MessageRef<'_>, received_at: &str) -> String {
    let headers = mail.headers();
    let mut lines = vec![
        format!("Received: {received_at}"),
        format!("From: {}", list(headers.from())),
    ];
    for (name, addresses) in [
        ("Reply-To", headers.reply_to()),
        ("To", headers.to()),
        ("Cc", headers.cc()),
    ] {
        if addresses.is_some() {
            lines.push(format!("{name}: {}", list(addresses)));
        }
    }
    let subject = one_line(headers.subject().unwrap_or_default());
    lines.push(format!("Subject: {subject}"));
    let attachments: Vec<_> = mail
        .attachments()
        .map(|part| one_line(part.attachment_name().unwrap_or("unnamed")))
        .collect();
    if !attachments.is_empty() {
        let names = attachments.join(", ");
        lines.push(format!("Attachments, which can't be read: {names}"));
    }

    let mut text = lines.join("\n");
    // Its links are absolute, as there is nothing to complete them with.
    let base = Url::parse("about:blank").expect("it is valid");
    for part in mail.text_body() {
        let body = match part.kind() {
            PartKind::Html => part.html_utf8().map(|page| html::to_text(&page, &base)),
            _ => part.text().map(|text| text.replace("\r\n", "\n")),
        };
        text.push_str("\n\n");
        text.push_str(body.unwrap_or_default().trim());
    }
    text
}

fn list(addresses: Option<AddressList<'_>>) -> String {
    addresses
        .into_iter()
        .flat_map(|list| list.mailboxes())
        .take(20)
        .map(|mailbox| display(mailbox.name(), mailbox.address()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The address is always shown: anyone can choose any name.
fn display(name: Option<&str>, address: Option<&str>) -> String {
    let address = cut(&one_line(address.unwrap_or("unknown")), 60);
    match name.map(one_line) {
        Some(name) if !name.is_empty() => format!("{} <{address}>", cut(&name, 30)),
        _ => address,
    }
}

/// Encoded headers can hold line breaks.
fn one_line(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

pub(super) struct NewMail(pub(super) Mail);

impl Watch for NewMail {
    fn name(&self) -> &str {
        "new_mail"
    }

    fn description(&self) -> &str {
        "A mail has just been received, whoever sent it. It is given as list_mails does, without \
         its text."
    }

    fn look(&self, since: Option<&str>) -> Result<News, BoxError> {
        let since = since.map(MailId::parse).transpose()?;
        let (last, text) = self.0.0.news(since)?;
        Ok(News {
            position: last.to_string(),
            text,
        })
    }
}

pub(super) struct ListMails(pub(super) Mail);

impl Skill for ListMails {
    fn name(&self) -> &str {
        "list_mails"
    }

    fn description(&self) -> &str {
        "Lists received mails, oldest first, without their text. The input is the id of the last \
         mail you know, to list only the newer ones: keep it in your notes. An empty input lists \
         the 12 latest mails."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        let after = match input.trim() {
            "" => None,
            id => Some(MailId::parse(id)?),
        };
        self.0.0.list(after)
    }
}

pub(super) struct ReadMail(pub(super) Mail);

impl Skill for ReadMail {
    fn name(&self) -> &str {
        "read_mail"
    }

    fn description(&self) -> &str {
        "Reads a mail, which stays unread for the human. The input is its id. Long mails are read \
         in parts: the output then ends with the character to continue from, to be given alone on \
         a second line of the input."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        let (id, start) = split_start(input)?;
        self.0.0.read(MailId::parse(id)?, start)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::super::fake::{Fake, VALIDITY};
    use super::*;
    use crate::text::MAX_CHARS;

    fn mail(headers: &str, text: &str) -> Vec<u8> {
        format!("{headers}\n\n{text}")
            .replace('\n', "\r\n")
            .into_bytes()
    }

    fn simple(uid: u32) -> (u32, Vec<u8>) {
        let headers = format!("From: Bob <bob@example.com>\nSubject: Mail {uid}");
        (uid, mail(&headers, "Hello"))
    }

    fn read(raw: Vec<u8>) -> String {
        Fake::new(vec![(3, raw)]).run("read_mail", "17-3").unwrap()
    }

    /// The numbers of the mails listed, and the last line if it is a note.
    fn list(fake: &Fake, input: &str) -> (Vec<u32>, Option<String>) {
        let output = fake.run("list_mails", input).unwrap();
        let mut lines: Vec<_> = output.lines().collect();
        let note = lines.pop_if(|line| !line.starts_with('{'));
        let uids = lines.into_iter().map(|line| {
            let mail: Value = serde_json::from_str(line).unwrap();
            MailId::parse(mail["id"].as_str().unwrap()).unwrap().uid
        });
        (uids.collect(), note.map(str::to_owned))
    }

    #[test]
    fn mails_are_listed_with_what_matters() {
        let fake = Fake::new(vec![(
            3,
            mail(
                "From: =?utf-8?q?Zo=C3=A9?= <zoe@example.com>\n\
                 Subject: =?utf-8?q?=C3=89t=C3=A9=0A=22fake=22?=\nDate: Mon, 1 Jan 2001 00:00:00 +0000",
                "Hello",
            ),
        )]);
        let output = fake.run("list_mails", "").unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&output).unwrap(),
            json!({
                "id": format!("{VALIDITY}-3"),
                "received_at": "2026-12-23 09:12:00 +01:00",
                "from": "Zoé <zoe@example.com>",
                "subject": "Été \"fake\"",
                "unread": true,
            })
        );
    }

    #[test]
    fn new_mails_are_listed_from_the_last_one_known() {
        let fake = Fake::new((1..=30).map(|i| simple(i * 2)).collect());
        let uids = |range: std::ops::RangeInclusive<u32>| range.map(|i| i * 2).collect::<Vec<_>>();

        let (latest, note) = list(&fake, "");
        assert_eq!(latest, uids(19..=30));
        assert!(note.unwrap().contains("older"));

        let (newer, note) = list(&fake, "17-20");
        assert_eq!(newer, uids(11..=22));
        assert_eq!(note.unwrap(), "[there are more: list those after 17-44]");
        assert_eq!(list(&fake, "17-44"), (uids(23..=30), None));

        for id in ["17-60", "17-4294967295"] {
            assert_eq!(fake.run("list_mails", id).unwrap(), "(no new mail)");
        }
    }

    #[test]
    fn new_mails_are_told_once() {
        let look = |mails: &[u32], since: Option<&str>| {
            let fake = Fake::new(mails.iter().map(|uid| simple(*uid)).collect());
            let news = fake.mail.unwrap().watch().look(since).unwrap();
            let count = news.text.map_or(0, |text| text.lines().count());
            (news.position, count)
        };
        assert_eq!(look(&[], None), ("17-0".into(), 0));
        assert_eq!(look(&[3], Some("17-0")), ("17-3".into(), 1));
        // Those received before are not new.
        assert_eq!(look(&[3, 5], None), ("17-5".into(), 0));
        assert_eq!(look(&[3, 5], Some("17-5")), ("17-5".into(), 0));
        assert_eq!(look(&[3, 5, 8, 9], Some("17-5")), ("17-9".into(), 2));
        assert_eq!(look(&[3, 5], Some("16-1")), ("17-5".into(), 0));
        let many: Vec<u32> = (1..=20).collect();
        assert_eq!(look(&many, Some("17-0")), ("17-12".into(), 12));
        assert_eq!(look(&many, Some("17-12")), ("17-20".into(), 8));
    }

    #[test]
    fn empty_mailbox_tells_where_to_start() {
        let output = Fake::new(vec![]).run("list_mails", "").unwrap();
        assert!(output.contains("17-0"), "{output}");
        assert_eq!(list(&Fake::new(vec![simple(1)]), "17-0"), (vec![1], None));
    }

    #[test]
    fn full_list_is_not_cut_by_brains() {
        let long = "é".repeat(300);
        let headers = format!(
            "From: {long} <{}@example.com>\nSubject: {long}",
            "a".repeat(300)
        );
        let mails = (1..=20).map(|uid| (uid, mail(&headers, ""))).collect();
        let output = Fake::new(mails).run("list_mails", "").unwrap();
        assert!(output.chars().count() < 4_000, "{}", output.chars().count());
    }

    #[test]
    fn mail_is_read_with_its_headers() {
        let text = read(mail(
            "From: Bob <bob@example.com>\nReply-To: evil@example.org\n\
             To: ada@example.com, Carl <carl@example.com>\nSubject: Hi\n\
             Content-Type: text/plain; charset=iso-8859-1\nContent-Transfer-Encoding: quoted-printable",
            "=E9t=E9\n\nBye",
        ));
        assert_eq!(
            text,
            "Received: 2026-12-23 09:12:00 +01:00\nFrom: Bob <bob@example.com>\n\
             Reply-To: evil@example.org\nTo: ada@example.com, Carl <carl@example.com>\n\
             Subject: Hi\n\nété\n\nBye"
        );
    }

    #[test]
    fn plain_text_is_preferred_and_attachments_are_named() {
        let text = read(mail(
            "Subject: Hi\nContent-Type: multipart/mixed; boundary=b",
            "--b\nContent-Type: multipart/alternative; boundary=c\n\n\
             --c\nContent-Type: text/plain\n\nplain\n--c\nContent-Type: text/html\n\n<b>html</b>\n--c--\n\
             --b\nContent-Type: application/pdf\nContent-Disposition: attachment; filename=bill.pdf\n\n\
             PDF\n--b--\n",
        ));
        assert!(text.ends_with("\n\nplain"), "{text}");
        assert!(text.contains("bill.pdf"), "{text}");
        assert!(!text.contains("PDF"), "{text}");
    }

    #[test]
    fn html_is_read_as_text() {
        let text = read(mail(
            "Subject: Hi\nContent-Type: text/html; charset=utf-8",
            "<style>x</style><p>Il <b>pleut</b>.</p><a href='https://a.com/x'>Suite</a><a href='/y'>Ici</a>",
        ));
        assert!(
            text.ends_with("\n\nIl pleut.\n\nSuite (https://a.com/x)Ici"),
            "{text}"
        );
    }

    #[test]
    fn long_and_big_mails_are_read_in_parts() {
        // 99 characters, and 100 bytes once sent.
        let line = "a".repeat(98) + "\n";
        let fake = Fake::new(vec![
            (1, mail("Subject: Long", &"a".repeat(2 * MAX_CHARS))),
            (2, mail("Subject: Big", &line.repeat(MAX_SIZE / 50))),
        ]);
        let first = fake.run("read_mail", "17-1").unwrap();
        assert!(first.ends_with("[continues from character 3500]"));
        assert!(fake.run("read_mail", "17-1\n7000").unwrap().ends_with('a'));

        let end = format!("17-2\n{}", MAX_SIZE / 100 * 99);
        let end = fake.run("read_mail", &end).unwrap();
        assert!(end.ends_with("only its beginning was read]"), "{end}");
    }

    #[test]
    fn reading_changes_nothing() {
        let fake = Fake::new(vec![simple(1)]);
        fake.run("list_mails", "").unwrap();
        fake.run("list_mails", "17-0").unwrap();
        fake.run("read_mail", "17-1").unwrap();

        for command in fake.imap_commands() {
            let allowed = ["LOGIN ", "EXAMINE ", "UID SEARCH ", "LOGOUT"]
                .iter()
                .any(|start| command.starts_with(start))
                || (command.contains("FETCH ") && command.contains("BODY.PEEK["));
            assert!(allowed, "{command}");
        }
    }

    #[test]
    fn wrong_ids_are_errors() {
        let fake = Fake::new(vec![simple(1)]);
        for (id, expected) in [
            ("17-2", "there is no mail 17-2"),
            ("16-1", "ids have changed"),
            ("1", "not the id"),
            ("17-1:*", "not the id"),
            ("", "not the id"),
        ] {
            let error = fake.run("read_mail", id).unwrap_err();
            assert!(error.contains(expected), "{id}: {error}");
        }
        assert!(fake.run("list_mails", "16-1").is_err());
    }

    #[test]
    fn strange_mails_can_be_read() {
        for raw in [
            &b"\r\n\r\n"[..],
            b"\xff\xfe: \x00\r\n\r\n\xff",
            b"Subject\r\n\r\n",
        ] {
            let fake = Fake::new(vec![(1, raw.to_vec())]);
            fake.run("list_mails", "").unwrap();
            let _ = fake.run("read_mail", "17-1");
        }
    }
}
