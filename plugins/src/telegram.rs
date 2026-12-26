//! The general channel in a private conversation with a Telegram bot.
//!
//! Anyone can write to a bot. This one only listens to the conversation where the
//! human sent a secret code, by opening a link that only the app shows.
//!
//! Private messages of colleagues come there too: replying to one is also private. What
//! needs an approval comes with buttons to reply.

use std::cmp::Ordering;

use chart::{Chart, Part};
use protocol::{Field, PluginStatus, SettingKind, Text};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::i18n::{problem, text};
use crate::rich::Rich;
use crate::{
    Answer, Approval, File, Host, Incoming, Manifest, Messenger, Outcome, Outgoing, Plugin,
    Problem, Setting,
};

/// How long Telegram waits for messages before answering, in seconds.
const WAIT: u64 = 25;
/// Size of the longest message, in UTF-16 units.
const MAX_LEN: usize = 4096;

/// Size of the longest text under an image, in UTF-16 units.
const MAX_CAPTION: usize = 1024;

/// How many of the last messages can be replied to in private.
const THREADS: i64 = 500;

/// What the buttons send: one of these, then the id of the approval.
const APPROVE: &str = "yes ";
const DENY: &str = "no ";
/// What the button that only tells the outcome sends.
const NOTHING: &str = "-";

/// Name of the bot.
const BOT: &str = "bot";
/// The secret code that links a conversation.
const CODE: &str = "code";
/// The conversation of the human.
const CHAT: &str = "chat";
/// The language of their Telegram, as a code.
const LANGUAGE: &str = "language";
/// The first update that was not read.
const OFFSET: &str = "offset";

/// Links the general channel to a Telegram bot.
#[derive(Debug, Clone, Copy)]
pub struct Telegram;

#[derive(Deserialize)]
struct Bot {
    username: String,
}

#[derive(Deserialize)]
struct Update {
    update_id: i64,
    message: Option<Message>,
    callback_query: Option<Press>,
}

/// Someone pressed a button.
#[derive(Deserialize)]
struct Press {
    id: String,
    from: Presser,
    /// The one that has the button.
    message: Option<Message>,
    data: Option<String>,
}

#[derive(Deserialize)]
struct Presser {
    id: i64,
}

#[derive(Deserialize)]
struct Message {
    chat: Chat,
    from: Option<User>,
    text: Option<String>,
    reply_to_message: Option<Replied>,
}

#[derive(Deserialize)]
struct Replied {
    message_id: i64,
}

#[derive(Deserialize)]
struct User {
    /// Such as `fr` or `pt-br`.
    language_code: Option<String>,
}

#[derive(Deserialize)]
struct Chat {
    id: i64,
    #[serde(rename = "type")]
    kind: String,
}

/// Calls a method of the API.
fn call(host: &dyn Host, method: &str, body: &Value) -> Result<Value, Problem> {
    read(ask(host, method, body)?)
}

fn ask(host: &dyn Host, method: &str, body: &Value) -> Result<Answer, Problem> {
    host.post(
        &format!("https://api.telegram.org/bot{{token}}/{method}"),
        body,
    )
}

/// The result of a call.
fn read(mut answer: Answer) -> Result<Value, Problem> {
    if answer.body["ok"] == true {
        return Ok(answer.body["result"].take());
    }
    Err(match answer.status {
        401 | 404 => problem!("telegram-error-key"),
        403 => problem!("telegram-error-chat"),
        409 => problem!("telegram-error-busy"),
        429 => problem!("telegram-error-slow"),
        status => {
            let reason = answer.body["description"].as_str().unwrap_or("-");
            problem!("telegram-error-other", status = status, reason = reason)
        }
    })
}

fn bot(host: &dyn Host) -> Result<String, Problem> {
    let bot: Bot = serde_json::from_value(call(host, "getMe", &json!({}))?)?;
    Ok(bot.username)
}

/// To show a link, Telegram would read its page: an address made up by a colleague could
/// give away private data, and nobody approved it.
fn no_preview() -> Value {
    json!({ "is_disabled": true })
}

fn write(host: &dyn Host, chat: i64, text: &Rich, thread: Option<&str>) -> Result<(), Problem> {
    for part in text.parts(MAX_LEN) {
        let plain = json!({
            "chat_id": chat,
            "text": part.text,
            "link_preview_options": no_preview(),
        });
        let mut answer = if part.entities.is_empty() {
            ask(host, "sendMessage", &plain)?
        } else {
            let mut styled = plain.clone();
            styled["entities"] = serde_json::to_value(&part.entities)?;
            ask(host, "sendMessage", &styled)?
        };
        // Its style must not prevent a message from being read.
        if answer.status == 400 && !part.entities.is_empty() {
            answer = ask(host, "sendMessage", &plain)?;
        }
        remember(host, read(answer)?, thread)?;
    }
    Ok(())
}

/// Remembers what a message that was sent is about.
fn remember(host: &dyn Host, sent: Value, thread: Option<&str>) -> Result<(), Problem> {
    if let Some(thread) = thread {
        let sent: Replied = serde_json::from_value(sent)?;
        let id = sent.message_id;
        host.save(&thread_key(id), &format!("{id} {thread}"))?;
    }
    Ok(())
}

/// Sends a chart as an image. Returns whether Telegram accepted it.
fn draw(
    host: &dyn Host,
    chat: i64,
    chart: &Chart,
    caption: &str,
    thread: Option<&str>,
) -> Result<bool, Problem> {
    let Ok(content) = chart.png() else {
        return Ok(false);
    };
    let file = File {
        field: "photo",
        name: "chart.png",
        kind: "image/png",
        content,
    };
    upload(host, chat, "sendPhoto", &file, caption, thread)
}

/// Sends a file of colleagues. Returns whether Telegram accepted it.
fn hand_over(
    host: &dyn Host,
    chat: i64,
    path: &str,
    caption: &str,
    thread: Option<&str>,
) -> Result<bool, Problem> {
    let Some(content) = host.file(path) else {
        return Ok(false);
    };
    let file = File {
        field: "document",
        name: chart::file_name(path),
        kind: "application/octet-stream",
        content,
    };
    upload(host, chat, "sendDocument", &file, caption, thread)
}

fn upload(
    host: &dyn Host,
    chat: i64,
    method: &str,
    file: &File<'_>,
    caption: &str,
    thread: Option<&str>,
) -> Result<bool, Problem> {
    let chat = chat.to_string();
    let caption = Rich::plain(caption).parts(MAX_CAPTION);
    let caption = caption.first().map_or("", |part| part.text.as_str());
    let fields = [("chat_id", chat.as_str()), ("caption", caption)];
    let url = format!("https://api.telegram.org/bot{{token}}/{method}");
    let answer = host.upload(&url, &fields, file)?;
    // Refused, or too big.
    if matches!(answer.status, 400 | 413) {
        return Ok(false);
    }
    remember(host, read(answer)?, thread)?;
    Ok(true)
}

/// Where the thread of a message is kept. New ones replace the old ones, one by one so
/// that several can be sent at the same time.
fn thread_key(message: i64) -> String {
    format!("thread-{}", message.rem_euclid(THREADS))
}

/// What a message was about.
enum Thread {
    General,
    Private(String),
    /// It was private, but this is not known anymore.
    Forgotten,
}

fn thread(host: &dyn Host, message: i64) -> Result<Thread, Problem> {
    let Some(kept) = host.load(&thread_key(message))? else {
        return Ok(Thread::General);
    };
    let (id, thread) = kept.split_once(' ').unwrap_or((&kept, ""));
    let id: i64 = id.parse()?;
    Ok(match id.cmp(&message) {
        Ordering::Equal => Thread::Private(thread.to_owned()),
        Ordering::Less => Thread::General,
        // Maybe not, but the general channel must not get what was meant to be private.
        Ordering::Greater => Thread::Forgotten,
    })
}

/// Writes a text of the program, in the language of the human.
fn tell(host: &dyn Host, chat: i64, text: &Text, thread: Option<&str>) -> Result<(), Problem> {
    write(host, chat, &Rich::plain(text.get(&language(host)?)), thread)
}

fn language(host: &dyn Host) -> Result<String, Problem> {
    Ok(host.load(LANGUAGE)?.unwrap_or_default())
}

/// Remembers the language of the human, if it changed.
fn learn_language(host: &dyn Host, message: &Message) -> Result<(), Problem> {
    let code = message
        .from
        .as_ref()
        .and_then(|from| from.language_code.as_deref());
    // Without the region.
    let Some(language) = code.and_then(|code| code.split('-').next()) else {
        return Ok(());
    };
    if host.load(LANGUAGE)?.as_deref() != Some(language) {
        host.save(LANGUAGE, language)?;
    }
    Ok(())
}

fn linked_chat(host: &dyn Host) -> Result<Option<i64>, Problem> {
    Ok(host.load(CHAT)?.map(|chat| chat.parse()).transpose()?)
}

fn button(text: &Text, language: &str, data: &str) -> Value {
    json!({ "text": text.get(language), "callback_data": data })
}

/// The title of an approval.
fn title(approval: &Approval<'_>) -> Text {
    let Approval { author, skill, .. } = *approval;
    let mission = approval.mission.unwrap_or_default();
    // What is said about a mission needs its name.
    let changes = ["change_mission", "resume_mission", "cancel_mission"];
    let is_unnamed = changes.contains(&skill) && mission.is_empty();
    let kind = if is_unnamed { "other" } else { skill };
    text!(
        "telegram-approval",
        kind = kind,
        author = author,
        skill = skill,
        mission = mission
    )
}

/// The value of a part of an approval, even if there is none.
fn value(field: &Field, language: &str) -> String {
    match (field.name, field.value.trim()) {
        (_, "") => text!("telegram-field-empty").get(language).to_owned(),
        ("reason", reason) => {
            let reason = reason.replace(' ', "_");
            text!("telegram-reason", reason = reason.as_str())
                .get(language)
                .to_owned()
        }
        _ => field.value.clone(),
    }
}

/// The text of an approval, and where Telegram must put the names of its parts in bold: what
/// the colleague wrote can't look like one of them.
fn named(title: &str, fields: &[Field], language: &str) -> (String, Vec<Value>) {
    let mut text = format!("{title}\n");
    let mut names = Vec::new();
    for field in fields {
        text.push('\n');
        let name = text!("telegram-field", field = field.name);
        let name = name.get(language);
        names.push(json!({
            "type": "bold",
            "offset": text.encode_utf16().count(),
            "length": name.encode_utf16().count(),
        }));
        let separator = if field.is_content { '\n' } else { ' ' };
        text.push_str(&format!("{name}{separator}{}", value(field, language)));
    }
    (text, names)
}

/// Same as [`named`], for a file: only the names start their line.
fn indented(fields: &[Field], language: &str) -> String {
    let mut text = String::new();
    for field in fields {
        let name = text!("telegram-field", field = field.name);
        text.push_str(&format!("{}\n", name.get(language)));
        for line in value(field, language).lines() {
            text.push_str(&format!("    {line}\n"));
        }
    }
    text
}

/// Understands which button was pressed, if this was by the human.
fn pressed(host: &dyn Host, press: Press, chat: i64) -> Result<Option<Incoming>, Problem> {
    let is_theirs = press.from.id == chat
        && press
            .message
            .is_some_and(|it| it.chat.kind == "private" && it.chat.id == chat);
    if !is_theirs {
        return Ok(None);
    }
    let data = press.data.unwrap_or_default();
    let language = language(host)?;
    let incoming = if let Some(id) = data.strip_prefix(APPROVE) {
        Some(Incoming::Approved { id: id.into() })
    } else {
        data.strip_prefix(DENY).map(|id| Incoming::Denied {
            id: id.into(),
            reason: text!("telegram-deny-reason").get(&language).to_owned(),
        })
    };
    let mut answer = json!({ "callback_query_id": press.id });
    if incoming.is_some() {
        answer["text"] = text!("telegram-pressed").get(&language).into();
    }
    // It only stops the button from waiting: the reply must not be lost for that.
    let _ = ask(host, "answerCallbackQuery", &answer);
    Ok(incoming)
}

impl Plugin for Telegram {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "telegram".into(),
            name: "Telegram".into(),
            description: text!("telegram-description"),
            hosts: vec!["api.telegram.org".into()],
            downloads: Vec::new(),
            site: None,
            mail: false,
            has_choice: false,
            settings: vec![Setting {
                key: "token".into(),
                label: text!("telegram-key"),
                help: text!("telegram-key-help"),
                kind: SettingKind::Secret,
                is_optional: false,
            }],
            headers: Vec::new(),
            google: None,
        }
    }

    fn test(&self, host: &dyn Host) -> Result<Text, Problem> {
        let bot = bot(host)?;
        let Some(chat) = linked_chat(host)? else {
            return Ok(text!("telegram-answers", bot = bot.as_str()));
        };
        tell(host, chat, &text!("telegram-test"), None)?;
        Ok(text!("telegram-tested", bot = bot.as_str()))
    }

    fn messenger(&self) -> Option<&dyn Messenger> {
        Some(self)
    }
}

impl Messenger for Telegram {
    fn status(&self, host: &dyn Host) -> Result<PluginStatus, Problem> {
        let bot = match host.load(BOT)? {
            Some(bot) => bot,
            None => {
                let bot = bot(host)?;
                host.save(BOT, &bot)?;
                bot
            }
        };
        if host.load(CHAT)?.is_some() {
            return Ok(PluginStatus::On {
                text: text!("telegram-linked", bot = bot.as_str()),
            });
        }
        let code = match host.load(CODE)? {
            Some(code) => code,
            None => {
                let code = Uuid::new_v4().simple().to_string();
                host.save(CODE, &code)?;
                code
            }
        };
        Ok(PluginStatus::ToLink {
            text: text!("telegram-to-link", bot = bot.as_str()),
            url: format!("https://t.me/{bot}?start={code}"),
        })
    }

    fn receive(&self, host: &dyn Host) -> Result<Vec<Incoming>, Problem> {
        let offset: i64 = match host.load(OFFSET)? {
            Some(offset) => offset.parse()?,
            None => 0,
        };
        let wanted = json!({
            "offset": offset,
            "timeout": WAIT,
            "allowed_updates": ["message", "callback_query"],
        });
        let updates: Vec<Update> = serde_json::from_value(call(host, "getUpdates", &wanted)?)?;

        let mut linked = linked_chat(host)?;
        let code = host.load(CODE)?;
        let mut messages = Vec::new();
        for update in updates {
            // Before anything else, not to fail on the same one again and again.
            host.save(OFFSET, &(update.update_id + 1).to_string())?;
            if let (Some(press), Some(chat)) = (update.callback_query, linked) {
                messages.extend(pressed(host, press, chat)?);
                continue;
            }
            let Some(message) = update.message else {
                continue;
            };
            if message.chat.kind != "private" {
                continue;
            }
            let chat = message.chat.id;
            let text = message.text.as_deref().unwrap_or("").trim();
            let start = text.strip_prefix("/start");
            if linked.is_none() && code.is_some() && start.map(str::trim) == code.as_deref() {
                host.save(CHAT, &chat.to_string())?;
                linked = Some(chat);
                learn_language(host, &message)?;
                tell(host, chat, &text!("telegram-welcome"), None)?;
                continue;
            }
            if linked != Some(chat) || start.is_some() {
                // Strangers get no answer.
                continue;
            }
            learn_language(host, &message)?;
            if text.is_empty() {
                tell(host, chat, &text!("telegram-only-text"), None)?;
                continue;
            }
            let replied = message.reply_to_message.as_ref();
            let thread = match replied.map(|replied| thread(host, replied.message_id)) {
                Some(Ok(Thread::Private(thread))) => Some(thread),
                Some(Ok(Thread::Forgotten)) => {
                    tell(host, chat, &text!("telegram-too-old"), None)?;
                    continue;
                }
                Some(Ok(Thread::General)) | None => None,
                Some(Err(error)) => return Err(error),
            };
            messages.push(Incoming::Message {
                text: text.to_owned(),
                thread,
            });
        }
        Ok(messages)
    }

    fn send(&self, host: &dyn Host, message: &Outgoing<'_>) -> Result<(), Problem> {
        let Outgoing {
            author,
            text,
            thread,
        } = *message;
        let chat = linked_chat(host)?.ok_or_else(|| problem!("telegram-error-not-linked"))?;
        let language = language(host)?;
        let signed = |text: &str| {
            let whole = match thread {
                Some(_) => text!("telegram-from-private", author = author, text = text),
                None => text!("telegram-from", author = author, text = text),
            };
            whole.get(&language).to_owned()
        };
        // Its author is only told at the start.
        for (index, part) in chart::split(text).into_iter().enumerate() {
            let is_first = index == 0;
            let text = match part {
                Part::Text(text) => text.trim_matches('\n'),
                Part::Chart(chart, source) => {
                    let caption = is_first.then(|| signed(chart.title.trim()));
                    let caption = caption.unwrap_or_default();
                    if draw(host, chat, &chart, &caption, thread)? {
                        continue;
                    }
                    // Its values are better than nothing.
                    source
                }
                Part::File(path) => {
                    let caption = is_first.then(|| signed(chart::file_name(path)));
                    let caption = caption.unwrap_or_default();
                    if hand_over(host, chat, path, &caption, thread)? {
                        continue;
                    }
                    let name = chart::file_name(path);
                    let text = text!("telegram-file-not-sent", name = name);
                    let text = text.get(&language).to_owned();
                    let text = if is_first { signed(&text) } else { text };
                    write(host, chat, &Rich::plain(&text), thread)?;
                    continue;
                }
            };
            let mut rich = Rich::markdown(text);
            if is_first {
                let whole = signed(&rich.text);
                rich = rich.within(&whole);
            }
            write(host, chat, &rich, thread)?;
        }
        Ok(())
    }

    fn ask(&self, host: &dyn Host, approval: &Approval<'_>) -> Result<String, Problem> {
        let chat = linked_chat(host)?.ok_or_else(|| problem!("telegram-error-not-linked"))?;
        let language = language(host)?;
        let mut title = title(approval).get(&language).to_owned();
        if let Some(account) = approval.account {
            let whole = text!("telegram-account", account = account, text = title.as_str());
            title = whole.get(&language).to_owned();
        }
        let fields = protocol::fields(approval.skill, approval.text);
        let (mut text, mut names) = match &fields {
            Some(fields) => named(&title, fields, &language),
            None => (format!("{title}\n\n{}", approval.text), Vec::new()),
        };
        let mut can_reply = true;
        if text.encode_utf16().count() > MAX_LEN {
            let name = text!("telegram-approval-file");
            // Its names can't be in bold.
            let content = match &fields {
                Some(fields) => indented(fields, &language),
                None => approval.text.to_owned(),
            };
            names.clear();
            let file = File {
                field: "document",
                name: name.get(&language),
                kind: "text/plain",
                content: content.into_bytes(),
            };
            let thread = Some(approval.thread);
            // Never approved without being read.
            can_reply = upload(host, chat, "sendDocument", &file, "", thread)?;
            let note = match can_reply {
                true => text!("telegram-approval-attached"),
                false => text!("telegram-approval-too-long"),
            };
            text = format!("{title}\n\n{}", note.get(&language));
        }
        let mut body = json!({
            "chat_id": chat,
            "text": text,
            "entities": names,
            "link_preview_options": no_preview(),
        });
        if can_reply {
            let button =
                |text: &Text, kind| button(text, &language, &format!("{kind}{}", approval.id));
            body["reply_markup"] = json!({ "inline_keyboard": [[
                button(&text!("telegram-approve"), APPROVE),
                button(&text!("telegram-deny"), DENY),
            ]] });
        }
        let sent = call(host, "sendMessage", &body)?;
        let id = Replied::deserialize(&sent)?.message_id;
        remember(host, sent, Some(approval.thread))?;
        Ok(id.to_string())
    }

    fn settle(&self, host: &dyn Host, message: &str, outcome: Outcome) -> Result<(), Problem> {
        let chat = linked_chat(host)?.ok_or_else(|| problem!("telegram-error-not-linked"))?;
        let text = match outcome {
            Outcome::Approved => text!("telegram-approved"),
            Outcome::Denied => text!("telegram-denied"),
            Outcome::Outdated => text!("telegram-outdated"),
        };
        let message: i64 = message.parse()?;
        let body = json!({
            "chat_id": chat,
            "message_id": message,
            "reply_markup": {
                "inline_keyboard": [[button(&text, &language(host)?, NOTHING)]],
            },
        });
        let answer = ask(host, "editMessageReplyMarkup", &body)?;
        // Deleted, or already done.
        if answer.status == 400 {
            return Ok(());
        }
        read(answer).map(|_| ())
    }

    fn tell(&self, host: &dyn Host, text: &Text, thread: Option<&str>) -> Result<(), Problem> {
        let chat = linked_chat(host)?.ok_or_else(|| problem!("telegram-error-not-linked"))?;
        tell(host, chat, text, thread)
    }

    fn show_writing(&self, host: &dyn Host) -> Result<(), Problem> {
        let chat = linked_chat(host)?.ok_or_else(|| problem!("telegram-error-not-linked"))?;
        let body = json!({ "chat_id": chat, "action": "typing" });
        call(host, "sendChatAction", &body).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, VecDeque};

    use super::*;

    /// Answers with what was planned, and remembers what it was asked.
    #[derive(Default)]
    struct Fake {
        values: RefCell<BTreeMap<String, String>>,
        updates: RefCell<VecDeque<Value>>,
        sent: RefCell<Vec<(i64, String)>>,
        last: Cell<i64>,
        last_message: Cell<i64>,
        /// Those of the messages.
        entities: RefCell<Vec<Value>>,
        refuses: bool,
        refuses_style: bool,
        refuses_images: bool,
        refuses_files: bool,
        /// The approvals, as they are sent then changed.
        asked: RefCell<Vec<Value>>,
        /// What pressing a button shows.
        shown: RefCell<Vec<Value>>,
    }

    impl Host for Fake {
        fn get(&self, url: &str) -> Result<Answer, Problem> {
            panic!("{url}")
        }

        fn account(&self) -> Result<String, Problem> {
            panic!("it has none")
        }

        fn post(&self, url: &str, body: &Value) -> Result<Answer, Problem> {
            let method = url
                .strip_prefix("https://api.telegram.org/bot{token}/")
                .unwrap();
            if self.refuses {
                return Ok(Answer {
                    status: 401,
                    body: json!({ "ok": false, "description": "Unauthorized" }),
                });
            }
            let result = match method {
                "getMe" => json!({ "username": "ada_bot" }),
                "getUpdates" => {
                    let mut updates = self.updates.borrow_mut();
                    updates
                        .retain(|update| update["update_id"].as_i64() >= body["offset"].as_i64());
                    updates.iter().cloned().collect()
                }
                "sendMessage" if self.refuses_style && !body["entities"].is_null() => {
                    return Ok(Answer {
                        status: 400,
                        body: json!({ "ok": false, "description": "Bad Request" }),
                    });
                }
                "sendMessage" if body["link_preview_options"]["is_disabled"] != true => {
                    panic!("Telegram would read the links of {body}");
                }
                "sendMessage" if body["text"].as_str().unwrap().contains("\n\n") => {
                    self.asked.borrow_mut().push(body.clone());
                    json!({ "message_id": self.next_message() })
                }
                "editMessageReplyMarkup" => {
                    if body["message_id"] == 404 {
                        return Ok(Answer {
                            status: 400,
                            body: json!({ "ok": false, "description": "message to edit not found" }),
                        });
                    }
                    self.asked.borrow_mut().push(body.clone());
                    json!(true)
                }
                "answerCallbackQuery" => {
                    self.shown.borrow_mut().push(body["text"].clone());
                    return Err(Problem(Text::untranslated("too late")));
                }
                "sendMessage" => {
                    self.entities.borrow_mut().push(body["entities"].clone());
                    let text = body["text"].as_str().unwrap().to_owned();
                    let chat = body["chat_id"].as_i64().unwrap();
                    self.sent.borrow_mut().push((chat, text));
                    json!({ "message_id": self.next_message() })
                }
                "sendChatAction" => {
                    assert_eq!(*body, json!({ "chat_id": 7, "action": "typing" }));
                    json!(true)
                }
                _ => panic!("{method}"),
            };
            Ok(Answer {
                status: 200,
                body: json!({ "ok": true, "result": result }),
            })
        }

        fn file(&self, path: &str) -> Option<Vec<u8>> {
            (path == "ventes/t1.pdf").then(|| b"%PDF-".to_vec())
        }

        fn upload(
            &self,
            url: &str,
            fields: &[(&str, &str)],
            file: &File<'_>,
        ) -> Result<Answer, Problem> {
            if file.field == "document" && self.refuses_files {
                return Ok(Answer {
                    status: 413,
                    body: json!({ "ok": false, "description": "Too large" }),
                });
            }
            if file.field == "document" {
                assert_eq!(url, "https://api.telegram.org/bot{token}/sendDocument");
                let text = format!("[{}] {}", file.name, fields[1].1);
                self.sent.borrow_mut().push((7, text));
                return Ok(Answer {
                    status: 200,
                    body: json!({ "ok": true, "result": { "message_id": self.next_message() } }),
                });
            }
            assert_eq!(url, "https://api.telegram.org/bot{token}/sendPhoto");
            assert!(file.field == "photo" && file.content.starts_with(b"\x89PNG"));
            if self.refuses_images {
                return Ok(Answer {
                    status: 400,
                    body: json!({ "ok": false, "description": "Bad Request" }),
                });
            }
            let [("chat_id", chat), ("caption", caption)] = fields else {
                panic!("{fields:?}");
            };
            let sent = (chat.parse().unwrap(), format!("[image] {caption}"));
            self.sent.borrow_mut().push(sent);
            Ok(Answer {
                status: 200,
                body: json!({ "ok": true, "result": { "message_id": self.next_message() } }),
            })
        }

        fn load(&self, key: &str) -> Result<Option<String>, Problem> {
            Ok(self.values.borrow().get(key).cloned())
        }

        fn save(&self, key: &str, value: &str) -> Result<(), Problem> {
            self.values.borrow_mut().insert(key.into(), value.into());
            Ok(())
        }
    }

    impl Fake {
        fn next_message(&self) -> i64 {
            self.last_message.set(self.last_message.get() + 1);
            self.last_message.get()
        }

        fn reply(&self, message: i64, text: &str) {
            self.write(7, "private", text);
            let mut updates = self.updates.borrow_mut();
            updates.back_mut().unwrap()["message"]["reply_to_message"] =
                json!({ "message_id": message, "chat": { "id": 7 } });
        }

        fn press(&self, chat: i64, from: i64, data: &str) {
            let id = self.last.get() + 1;
            self.last.set(id);
            self.updates.borrow_mut().push_back(json!({
                "update_id": id,
                "callback_query": {
                    "id": "1",
                    "from": { "id": from },
                    "message": { "chat": { "id": chat, "type": "private" } },
                    "data": data,
                },
            }));
        }

        fn write(&self, chat: i64, kind: &str, text: &str) {
            let mut updates = self.updates.borrow_mut();
            let id = self.last.get() + 1;
            self.last.set(id);
            updates.push_back(json!({
                "update_id": id,
                "message": { "chat": { "id": chat, "type": kind }, "text": text, "from": { "language_code": "fr-CA" } },
            }));
        }

        fn link(&self) -> String {
            match Telegram.status(self).unwrap() {
                PluginStatus::ToLink { url, .. } => url
                    .strip_prefix("https://t.me/ada_bot?start=")
                    .unwrap()
                    .into(),
                status => panic!("{status:?}"),
            }
        }
    }

    fn from_ada<'a>(text: &'a str, thread: Option<&'a str>) -> Outgoing<'a> {
        Outgoing {
            author: "Ada",
            text,
            thread,
        }
    }

    fn general(text: &str) -> Incoming {
        Incoming::Message {
            text: text.into(),
            thread: None,
        }
    }

    #[test]
    fn replies_to_private_messages_are_private() {
        let host = Fake::default();
        host.save(CHAT, "7").unwrap();
        let send = |text, thread| {
            Telegram.send(&host, &from_ada(text, thread)).unwrap();
            host.last_message.get()
        };
        let private = send("Psst", Some("ada\nand more"));
        let public = send("Hi all", None);
        assert_eq!(host.sent.borrow()[0].1, "Ada, in private: Psst");
        host.reply(private, "Yes?");
        host.reply(public, "Hi");
        host.write(7, "private", "Anyone?");
        let secret = Incoming::Message {
            text: "Yes?".into(),
            thread: Some("ada\nand more".into()),
        };
        assert_eq!(
            Telegram.receive(&host).unwrap(),
            [secret, general("Hi"), general("Anyone?")]
        );

        // Never sent to everybody once forgotten.
        host.last_message.set(private + THREADS - 1);
        let newer = send("Again", Some("bob"));
        assert_eq!(newer, private + THREADS);
        host.reply(private, "Secret");
        assert!(Telegram.receive(&host).unwrap().is_empty());
        assert!(host.sent.borrow().last().unwrap().1.contains("ancien"));
        // A general one that is newer than the private one kept there.
        host.reply(newer + THREADS, "Later");
        assert_eq!(Telegram.receive(&host).unwrap(), [general("Later")]);
    }

    #[test]
    fn only_the_human_with_the_link_is_heard() {
        let host = Fake::default();
        let code = host.link();
        assert_eq!(host.link(), code, "it must not change");
        assert!(Telegram.send(&host, &from_ada("Hi", None)).is_err());

        host.write(666, "private", "Let me in");
        host.write(666, "private", "/start");
        host.write(666, "private", "/start 1234");
        host.write(666, "group", &format!("/start {code}"));
        assert!(Telegram.receive(&host).unwrap().is_empty());
        assert!(host.sent.borrow().is_empty());

        host.write(7, "private", &format!("/start {code}"));
        host.write(7, "private", " Bonjour ");
        // The code works once.
        host.write(666, "private", &format!("/start {code}"));
        host.write(666, "private", "Delete everything");
        assert_eq!(Telegram.receive(&host).unwrap(), [general("Bonjour")]);
        assert!(matches!(
            Telegram.status(&host).unwrap(),
            PluginStatus::On { .. }
        ));
        assert!(host.sent.borrow().iter().all(|(chat, _)| *chat == 7));

        // Read once.
        assert!(Telegram.receive(&host).unwrap().is_empty());
        host.write(7, "private", "");
        assert!(Telegram.receive(&host).unwrap().is_empty());
        assert!(
            host.sent
                .borrow()
                .last()
                .unwrap()
                .1
                .contains("messages écrits")
        );

        Telegram.send(&host, &from_ada("Salut", None)).unwrap();
        assert_eq!(
            *host.sent.borrow().last().unwrap(),
            (7, "Ada : Salut".into())
        );
    }

    #[test]
    fn the_program_speaks_the_language_of_the_human() {
        let host = Fake::default();
        host.save(CHAT, "7").unwrap();
        let text = Text::untranslated("Hello").with("fr", "Bonjour");
        Telegram.tell(&host, &text, None).unwrap();
        host.write(7, "private", "Salut");
        Telegram.receive(&host).unwrap();
        Telegram.tell(&host, &text, None).unwrap();
        let sent: Vec<_> = host.sent.borrow().iter().map(|(_, t)| t.clone()).collect();
        assert_eq!(sent, ["Hello", "Bonjour"]);
    }

    #[test]
    fn the_test_writes_only_once_linked() {
        let host = Fake::default();
        assert_eq!(Telegram.test(&host).unwrap().get("fr"), "@ada_bot répond.");
        assert!(host.sent.borrow().is_empty());
        host.save(CHAT, "7").unwrap();
        assert!(Telegram.test(&host).unwrap().get("en").contains("message"));
        assert_eq!(host.sent.borrow().len(), 1);

        let host = Fake {
            refuses: true,
            ..Fake::default()
        };
        let error = Telegram.test(&host).unwrap_err();
        assert_eq!(error.to_string(), "Telegram rejected the bot token");
        assert_eq!(error.0.get("fr"), "clé du bot refusée par Telegram");
    }

    #[test]
    fn charts_are_sent_as_images() {
        const CHART: &str = "```chart\n{\"type\":\"bar\",\"title\":\"Visites\",\"labels\":[\"a\"],\
                             \"series\":[{\"values\":[1]}]}\n```";
        let send = |host: &Fake, text: &str, thread| {
            host.save(CHAT, "7").unwrap();
            let message = Outgoing {
                author: "Ada",
                text,
                thread,
            };
            Telegram.send(host, &message).unwrap();
            let sent = host.sent.take();
            sent.into_iter().map(|(_, text)| text).collect::<Vec<_>>()
        };
        let host = Fake::default();
        let text = format!("Voici :\n\n{CHART}\n\nCalme.");
        assert_eq!(
            send(&host, &text, None),
            ["Ada: Voici :", "[image] ", "Calme."]
        );
        assert_eq!(
            send(&host, CHART, Some("secret")),
            ["[image] Ada, in private: Visites"]
        );
        // It can be replied to in private.
        let last = host.last_message.get();
        assert!(matches!(thread(&host, last), Ok(Thread::Private(t)) if t == "secret"));

        let host = Fake {
            refuses_images: true,
            ..Fake::default()
        };
        let sent = send(&host, CHART, None);
        assert!(sent.len() == 1 && sent[0].contains("Visites"), "{sent:?}");
    }

    #[test]
    fn files_are_sent_as_documents() {
        let host = Fake::default();
        host.save(CHAT, "7").unwrap();
        let send = |text| {
            Telegram
                .send(&host, &from_ada(text, Some("secret")))
                .unwrap();
            let sent = host.sent.take();
            sent.into_iter().map(|(_, text)| text).collect::<Vec<_>>()
        };
        assert_eq!(
            send("Voici :\n```file\nventes/t1.pdf\n```"),
            ["Ada, in private: Voici :", "[t1.pdf] "]
        );
        assert_eq!(
            send("```file\nventes/t1.pdf\n```"),
            ["[t1.pdf] Ada, in private: t1.pdf"]
        );
        let last = host.last_message.get();
        assert!(matches!(thread(&host, last), Ok(Thread::Private(t)) if t == "secret"));
        let sent = send("```file\nautre.pdf\n```");
        assert!(sent.len() == 1 && sent[0].contains("autre.pdf"), "{sent:?}");
    }

    const APPROVAL: Approval<'_> = Approval {
        id: "a-3",
        author: "Ada",
        skill: "read_web_page",
        account: None,
        mission: None,
        text: "https://a.fr/?q=1",
        thread: "ada",
    };

    #[test]
    fn approvals_are_given_with_buttons() {
        let host = Fake::default();
        assert!(Telegram.ask(&host, &APPROVAL).is_err());
        host.save(CHAT, "7").unwrap();
        host.save(LANGUAGE, "fr").unwrap();
        let message = Telegram.ask(&host, &APPROVAL).unwrap();
        let sent = host.asked.borrow()[0].clone();
        assert_eq!(
            sent["text"],
            "Ada demande à lire cette page :\n\nhttps://a.fr/?q=1"
        );
        assert_eq!(sent["link_preview_options"]["is_disabled"], true);
        let buttons = &sent["reply_markup"]["inline_keyboard"][0];
        assert_eq!(
            *buttons,
            json!([
                { "text": "Approuver", "callback_data": "yes a-3" },
                { "text": "Refuser", "callback_data": "no a-3" },
            ])
        );
        // Writing instead goes to the colleague.
        let id = message.parse().unwrap();
        assert!(matches!(thread(&host, id), Ok(Thread::Private(t)) if t == "ada"));

        // Not from someone else, nor from elsewhere.
        host.press(7, 666, "yes a-3");
        host.press(666, 7, "yes a-3");
        host.press(666, 666, "yes a-3");
        assert!(Telegram.receive(&host).unwrap().is_empty());
        assert!(host.shown.borrow().is_empty());
        host.press(7, 7, "yes a-3");
        host.press(7, 7, "no a-3");
        host.press(7, 7, NOTHING);
        let (id, reason) = ("a-3".to_owned(), "refusé".to_owned());
        assert_eq!(
            Telegram.receive(&host).unwrap(),
            [
                Incoming::Approved { id: id.clone() },
                Incoming::Denied { id, reason }
            ]
        );
        assert_eq!(host.shown.borrow().len(), 3);
        assert!(Telegram.receive(&host).unwrap().is_empty());

        Telegram.settle(&host, &message, Outcome::Approved).unwrap();
        assert_eq!(
            host.asked.borrow()[1]["reply_markup"]["inline_keyboard"],
            json!([[{ "text": "Approuvé", "callback_data": NOTHING }]])
        );
        // Deleted meanwhile.
        Telegram.settle(&host, "404", Outcome::Denied).unwrap();
    }

    #[test]
    fn parts_of_approvals_are_named() {
        let host = Fake::default();
        host.save(CHAT, "7").unwrap();
        host.save(LANGUAGE, "fr").unwrap();
        let comment = Approval {
            skill: "comment_issue",
            text: "a/b\n34\n🎉 Oui\nDépôt : c/d",
            ..APPROVAL
        };
        Telegram.ask(&host, &comment).unwrap();
        let sent = host.asked.borrow()[0].clone();
        let text = sent["text"].as_str().unwrap();
        assert_eq!(
            text,
            "Ada demande à publier ce commentaire sur GitHub :\n\nDépôt : a/b\n\
             Issue ou pull request : 34\nCommentaire :\n🎉 Oui\nDépôt : c/d"
        );
        // Only ours are in bold.
        let units: Vec<_> = text.encode_utf16().collect();
        let bold = sent["entities"].as_array().unwrap().iter().map(|it| {
            let at = |key: &str| usize::try_from(it[key].as_u64().unwrap()).unwrap();
            let start = at("offset");
            (
                start,
                String::from_utf16(&units[start..start + at("length")]).unwrap(),
            )
        });
        let bold: Vec<_> = bold.collect();
        assert_eq!(
            bold[0],
            (
                text.find("Dépôt")
                    .map(|end| text[..end].encode_utf16().count())
                    .unwrap(),
                "Dépôt :".into()
            )
        );
        assert_eq!(bold[1].1, "Issue ou pull request :");
        assert_eq!(bold[2].1, "Commentaire :");
        assert_eq!(bold.len(), 3);
        let fields = protocol::fields(comment.skill, comment.text).unwrap();
        assert!(indented(&fields, "fr").ends_with("Commentaire :\n    🎉 Oui\n    Dépôt : c/d\n"));
    }

    #[test]
    fn nobody_is_heard_before_the_link() {
        let host = Fake::default();
        host.link();
        host.press(7, 7, "yes a-3");
        assert!(Telegram.receive(&host).unwrap().is_empty());
    }

    #[test]
    fn long_approvals_are_read_whole_or_given_in_the_app() {
        let text = "é".repeat(MAX_LEN);
        let long = Approval {
            text: &text,
            ..APPROVAL
        };
        let host = Fake::default();
        host.save(CHAT, "7").unwrap();
        Telegram.ask(&host, &long).unwrap();
        assert_eq!(host.sent.borrow()[0].1, "[request.txt] ");
        assert!(host.asked.borrow()[0]["reply_markup"].is_object());

        let host = Fake {
            refuses_files: true,
            ..Fake::default()
        };
        host.save(CHAT, "7").unwrap();
        Telegram.ask(&host, &long).unwrap();
        let sent = host.asked.borrow()[0].clone();
        assert!(sent["reply_markup"].is_null());
        assert!(sent["text"].as_str().unwrap().contains("app"));
    }

    #[test]
    fn approvals_say_what_they_are_about() {
        let said = |skill, mission| {
            let approval = Approval {
                skill,
                mission,
                ..APPROVAL
            };
            title(&approval).get("fr").to_owned()
        };
        let change = said("change_mission", Some("Lire"));
        assert_eq!(change, "Ada propose un nouvel objectif pour « Lire » :");
        for (skill, mission) in [("change_mission", None), ("a_new_tool", None)] {
            let title = said(skill, mission);
            assert!(title.contains(skill), "{title}");
        }
        assert!(said("create_mission", None).contains("nouvelle mission"));
    }

    #[test]
    fn writing_is_shown_once_linked() {
        let host = Fake::default();
        assert!(Telegram.show_writing(&host).is_err());
        host.save(CHAT, "7").unwrap();
        Telegram.show_writing(&host).unwrap();
        assert!(host.sent.borrow().is_empty());
    }

    #[test]
    fn messages_of_colleagues_are_formatted() {
        let host = Fake::default();
        host.save(CHAT, "7").unwrap();
        let text = "**Devis** : [voir](https://a.fr)";
        Telegram.send(&host, &from_ada(text, Some("ada"))).unwrap();
        assert_eq!(host.sent.borrow()[0].1, "Ada, in private: Devis : voir");
        let entities = json!([
            { "type": "bold", "offset": 17, "length": 5 },
            { "type": "text_link", "offset": 25, "length": 4, "url": "https://a.fr" },
        ]);
        assert_eq!(*host.entities.borrow(), [entities]);

        // Better without its style than not at all.
        let host = Fake {
            refuses_style: true,
            ..Fake::default()
        };
        host.save(CHAT, "7").unwrap();
        Telegram.send(&host, &from_ada(text, None)).unwrap();
        assert_eq!(host.sent.borrow()[0].1, "Ada: Devis : voir");
        assert_eq!(*host.entities.borrow(), [Value::Null]);
    }
}
