//! The general channel in a private conversation with a Telegram bot.
//!
//! Anyone can write to a bot. This one only listens to the conversation where the
//! human sent a secret code, by opening a link that only the app shows.

use protocol::{PluginStatus, SettingKind, Text};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::i18n::{problem, text};
use crate::{Host, Manifest, Plugin, Problem, Setting};

/// How long Telegram waits for messages before answering, in seconds.
const WAIT: u64 = 25;
/// Size of the longest message, in UTF-16 units.
const MAX_LEN: usize = 4096;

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
}

#[derive(Deserialize)]
struct Message {
    chat: Chat,
    from: Option<User>,
    text: Option<String>,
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
    let url = format!("https://api.telegram.org/bot{{token}}/{method}");
    let mut answer = host.post(&url, body)?;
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

fn write(host: &dyn Host, chat: i64, text: &str) -> Result<(), Problem> {
    for part in parts(text) {
        call(
            host,
            "sendMessage",
            &json!({ "chat_id": chat, "text": part }),
        )?;
    }
    Ok(())
}

/// Writes a text of the program, in the language of the human.
fn tell(host: &dyn Host, chat: i64, text: &Text) -> Result<(), Problem> {
    let language = host.load(LANGUAGE)?.unwrap_or_default();
    write(host, chat, text.get(&language))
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

/// Cuts what is too long for a message.
fn parts(text: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut len = 0;
    for c in text.chars() {
        if len + c.len_utf16() > MAX_LEN {
            parts.push(String::new());
            len = 0;
        }
        len += c.len_utf16();
        parts.last_mut().expect("never empty").push(c);
    }
    // Telegram refuses blank messages.
    parts.retain(|part| !part.trim().is_empty());
    parts
}

impl Plugin for Telegram {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "telegram".into(),
            name: "Telegram".into(),
            description: text!("telegram-description"),
            hosts: vec!["api.telegram.org".into()],
            settings: vec![Setting {
                key: "token".into(),
                label: text!("telegram-key"),
                help: text!("telegram-key-help"),
                kind: SettingKind::Secret,
            }],
        }
    }

    fn test(&self, host: &dyn Host) -> Result<Text, Problem> {
        let bot = bot(host)?;
        let Some(chat) = linked_chat(host)? else {
            return Ok(text!("telegram-answers", bot = bot.as_str()));
        };
        tell(host, chat, &text!("telegram-test"))?;
        Ok(text!("telegram-tested", bot = bot.as_str()))
    }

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

    fn receive(&self, host: &dyn Host) -> Result<Vec<String>, Problem> {
        let offset: i64 = match host.load(OFFSET)? {
            Some(offset) => offset.parse()?,
            None => 0,
        };
        let wanted = json!({
            "offset": offset,
            "timeout": WAIT,
            "allowed_updates": ["message"],
        });
        let updates: Vec<Update> = serde_json::from_value(call(host, "getUpdates", &wanted)?)?;

        let mut linked = linked_chat(host)?;
        let code = host.load(CODE)?;
        let mut messages = Vec::new();
        for update in updates {
            // Before anything else, not to fail on the same one again and again.
            host.save(OFFSET, &(update.update_id + 1).to_string())?;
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
                tell(host, chat, &text!("telegram-welcome"))?;
                continue;
            }
            if linked != Some(chat) || start.is_some() {
                // Strangers get no answer.
                continue;
            }
            learn_language(host, &message)?;
            if text.is_empty() {
                tell(host, chat, &text!("telegram-only-text"))?;
            } else {
                messages.push(text.to_owned());
            }
        }
        Ok(messages)
    }

    fn send(&self, host: &dyn Host, author: &str, text: &str) -> Result<(), Problem> {
        let chat = linked_chat(host)?.ok_or_else(|| problem!("telegram-error-not-linked"))?;
        let text = text!("telegram-from", author = author, text = text);
        tell(host, chat, &text)
    }

    fn tell(&self, host: &dyn Host, text: &Text) -> Result<(), Problem> {
        let chat = linked_chat(host)?.ok_or_else(|| problem!("telegram-error-not-linked"))?;
        tell(host, chat, text)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, VecDeque};

    use super::*;
    use crate::Answer;

    /// Answers with what was planned, and remembers what it was asked.
    #[derive(Default)]
    struct Fake {
        values: RefCell<BTreeMap<String, String>>,
        updates: RefCell<VecDeque<Value>>,
        sent: RefCell<Vec<(i64, String)>>,
        last: Cell<i64>,
        refuses: bool,
    }

    impl Host for Fake {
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
                "sendMessage" => {
                    let text = body["text"].as_str().unwrap().to_owned();
                    let chat = body["chat_id"].as_i64().unwrap();
                    self.sent.borrow_mut().push((chat, text));
                    json!({})
                }
                _ => panic!("{method}"),
            };
            Ok(Answer {
                status: 200,
                body: json!({ "ok": true, "result": result }),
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

    #[test]
    fn only_the_human_with_the_link_is_heard() {
        let host = Fake::default();
        let code = host.link();
        assert_eq!(host.link(), code, "it must not change");
        assert!(Telegram.send(&host, "Ada", "Hi").is_err());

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
        assert_eq!(Telegram.receive(&host).unwrap(), ["Bonjour"]);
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

        Telegram.send(&host, "Ada", "Salut").unwrap();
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
        Telegram.tell(&host, &text).unwrap();
        host.write(7, "private", "Salut");
        Telegram.receive(&host).unwrap();
        Telegram.tell(&host, &text).unwrap();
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
    fn long_messages_are_cut() {
        assert_eq!(parts("court"), ["court"]);
        assert!(parts("  ").is_empty());
        let long = "é🦀".repeat(3000);
        let parts = parts(&long);
        assert_eq!(parts.len(), 3);
        assert!(
            parts
                .iter()
                .all(|part| part.encode_utf16().count() <= MAX_LEN)
        );
        assert_eq!(parts.concat(), long);
    }
}
