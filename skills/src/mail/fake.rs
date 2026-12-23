//! Mail servers for tests, on this machine and without encryption.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use engine::BoxError;

use super::{Account, Mail};

pub(super) const VALIDITY: u32 = 17;

/// An account whose servers record what they receive.
#[derive(Clone)]
pub(super) struct Fake {
    /// Uids and raw mails.
    mails: Arc<Vec<(u32, Vec<u8>)>>,
    pub(super) mail: Option<Mail>,
    imap: Arc<Mutex<Vec<String>>>,
    smtp: Arc<Mutex<Vec<String>>>,
}

impl Fake {
    pub(super) fn new(mails: Vec<(u32, Vec<u8>)>) -> Self {
        let mut fake = Self {
            mails: Arc::new(mails),
            mail: None,
            imap: Arc::default(),
            smtp: Arc::default(),
        };
        let account = Account {
            address: "ada@example.com".into(),
            user: "ada".into(),
            password: "pass \"word\"".into(),
            imap: format!("127.0.0.1:{}", fake.serve(Self::imap)),
            smtp: format!("127.0.0.1:{}", fake.serve(Self::smtp)),
        };
        fake.mail = Some(Mail::with_encryption(account, false).unwrap());
        fake
    }

    pub(super) fn run(&self, name: &str, input: &str) -> Result<String, String> {
        let mut skills = self.mail.as_ref().unwrap().skills();
        let skill = skills.iter_mut().find(|skill| skill.name() == name);
        skill.unwrap().run(input).map_err(|error| error.to_string())
    }

    /// The commands received by the IMAP server, without their tags.
    pub(super) fn imap_commands(&self) -> Vec<String> {
        self.imap.lock().unwrap().clone()
    }

    /// The lines received by the SMTP server.
    pub(super) fn smtp_lines(&self) -> Vec<String> {
        self.smtp.lock().unwrap().clone()
    }

    fn serve(&self, handle: fn(&Self, TcpStream) -> Result<(), BoxError>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake = self.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                // The client may leave at any time.
                let _ = handle(&fake, stream.unwrap());
            }
        });
        port
    }

    fn imap(&self, mut stream: TcpStream) -> Result<(), BoxError> {
        let lines = BufReader::new(stream.try_clone()?).lines();
        stream.write_all(b"* OK ready\r\n")?;
        for line in lines {
            let line = line?;
            let (tag, command) = line.split_once(' ').ok_or("no tag")?;
            self.imap.lock().unwrap().push(command.into());

            let words: Vec<&str> = command.split(' ').collect();
            let status = match words.as_slice() {
                ["LOGIN", ..] if command != r#"LOGIN "ada" "pass \"word\"""# => {
                    "NO [AUTHENTICATIONFAILED] wrong password"
                }
                ["LOGIN", ..] => "OK done",
                ["EXAMINE", ..] => {
                    let len = self.mails.len();
                    write!(
                        stream,
                        "* {len} EXISTS\r\n* 0 RECENT\r\n* FLAGS (\\Seen)\r\n\
                         * OK [UIDVALIDITY {VALIDITY}] ok\r\n"
                    )?;
                    "OK [READ-ONLY] done"
                }
                ["UID", "SEARCH", "UID", range] => {
                    let first: u32 = range.trim_end_matches(":*").parse()?;
                    // As real servers do, `*` always matches the last mail.
                    let last = self.mails.last().map(|(uid, _)| *uid);
                    write!(stream, "* SEARCH")?;
                    for (uid, _) in self.mails.iter().rev() {
                        if *uid >= first || Some(*uid) == last {
                            write!(stream, " {uid}")?;
                        }
                    }
                    write!(stream, "\r\n")?;
                    "OK done"
                }
                ["UID", "FETCH", set, query @ ..] => {
                    let uids: Vec<u32> =
                        set.split(',').map(str::parse).collect::<Result<_, _>>()?;
                    for (i, (uid, mail)) in self.mails.iter().enumerate() {
                        if uids.contains(uid) {
                            respond(&mut stream, i + 1, *uid, mail, &query.join(" "))?;
                        }
                    }
                    "OK done"
                }
                ["FETCH", range, query @ ..] => {
                    let first: usize = range.trim_end_matches(":*").parse()?;
                    for (i, (uid, mail)) in self.mails.iter().enumerate().skip(first - 1) {
                        respond(&mut stream, i + 1, *uid, mail, &query.join(" "))?;
                    }
                    "OK done"
                }
                ["LOGOUT"] => {
                    stream.write_all(b"* BYE bye\r\n")?;
                    "OK done"
                }
                _ => "BAD unknown command",
            };
            write!(stream, "{tag} {status}\r\n")?;
        }
        Ok(())
    }

    fn smtp(&self, mut stream: TcpStream) -> Result<(), BoxError> {
        let lines = BufReader::new(stream.try_clone()?).lines();
        stream.write_all(b"220 ready\r\n")?;
        let mut data = false;
        for line in lines {
            let line = line?;
            self.smtp.lock().unwrap().push(line.clone());
            let answer = match line.split([' ', ':']).next().unwrap_or_default() {
                _ if data && line != "." => continue,
                "." => {
                    data = false;
                    "250 sent"
                }
                "EHLO" => "250-fake\r\n250 AUTH PLAIN",
                "AUTH" => "235 ok",
                "RCPT" if line.contains("unknown@") => "550 no such user",
                "MAIL" | "RCPT" | "RSET" | "NOOP" => "250 ok",
                "DATA" => {
                    data = true;
                    "354 go"
                }
                "QUIT" => "221 bye",
                _ => "500 unknown command",
            };
            write!(stream, "{answer}\r\n")?;
        }
        Ok(())
    }
}

/// Answers the only queries made by the client. Even uids are read.
fn respond(
    stream: &mut TcpStream,
    seq: usize,
    uid: u32,
    mail: &[u8],
    query: &str,
) -> Result<(), BoxError> {
    let (section, content) = if query.contains("BODY.PEEK[HEADER]") {
        let end = mail.windows(4).position(|w| w == b"\r\n\r\n");
        ("BODY[HEADER]", &mail[..end.ok_or("no text")? + 4])
    } else if let Some((_, max)) = query.split_once("BODY.PEEK[]<0.") {
        let max = max.trim_end_matches(">)").parse()?;
        ("BODY[]<0>", &mail[..mail.len().min(max)])
    } else {
        return Err("unexpected query".into());
    };
    let flags = if uid.is_multiple_of(2) { "\\Seen" } else { "" };
    write!(
        stream,
        "* {seq} FETCH (UID {uid} FLAGS ({flags}) RFC822.SIZE {} \
         INTERNALDATE \"23-Dec-2026 09:12:00 +0100\" {section} {{{}}}\r\n",
        mail.len(),
        content.len(),
    )?;
    stream.write_all(content)?;
    stream.write_all(b")\r\n")?;
    Ok(())
}

/// A server that never speaks TLS: returns its port, and what it receives.
pub(super) fn plain_server() -> (u16, Arc<Mutex<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let received = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&received);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.write_all(b"220 ready\r\n");
            let mut buffer = [0; 1024];
            while let Ok(len @ 1..) = stream.read(&mut buffer) {
                sent.lock().unwrap().extend_from_slice(&buffer[..len]);
                if stream.write_all(b"250 ok\r\n").is_err() {
                    break;
                }
            }
        }
    });
    (port, received)
}
