//! The general channel in a private conversation with a Telegram bot.
//!
//! Anyone can write to a bot. This one only listens to the conversation where the
//! human sent a secret code, by opening a link that only the app shows.

use protocol::{PluginStatus, SettingKind};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{BoxError, Host, Manifest, Plugin, Setting};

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
    text: Option<String>,
}

#[derive(Deserialize)]
struct Chat {
    id: i64,
    #[serde(rename = "type")]
    kind: String,
}

/// Calls a method of the API.
fn call(host: &dyn Host, method: &str, body: &Value) -> Result<Value, BoxError> {
    let url = format!("https://api.telegram.org/bot{{token}}/{method}");
    let mut answer = host.post(&url, body)?;
    if answer.body["ok"] == true {
        return Ok(answer.body["result"].take());
    }
    Err(match answer.status {
        401 | 404 => "Telegram refuse la clé du bot".into(),
        403 => {
            "Telegram refuse d'écrire dans la conversation : le bot y est peut-être bloqué".into()
        }
        409 => "ce bot est déjà utilisé par un autre programme".into(),
        429 => "Telegram demande de ralentir".into(),
        status => {
            let reason = answer.body["description"].as_str().unwrap_or("sans raison");
            format!("Telegram a répondu {status} : {reason}").into()
        }
    })
}

fn bot(host: &dyn Host) -> Result<String, BoxError> {
    let bot: Bot = serde_json::from_value(call(host, "getMe", &json!({}))?)?;
    Ok(bot.username)
}

fn write(host: &dyn Host, chat: i64, text: &str) -> Result<(), BoxError> {
    for part in parts(text) {
        call(
            host,
            "sendMessage",
            &json!({ "chat_id": chat, "text": part }),
        )?;
    }
    Ok(())
}

fn linked_chat(host: &dyn Host) -> Result<Option<i64>, BoxError> {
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
            description: "Le canal Général dans une conversation avec ton bot.".into(),
            hosts: vec!["api.telegram.org".into()],
            settings: vec![Setting {
                key: "token".into(),
                label: "Clé du bot".into(),
                help: "Écris /newbot à @BotFather sur Telegram : il te la donne.".into(),
                kind: SettingKind::Secret,
            }],
        }
    }

    fn test(&self, host: &dyn Host) -> Result<String, BoxError> {
        let bot = bot(host)?;
        let Some(chat) = linked_chat(host)? else {
            return Ok(format!("@{bot} répond."));
        };
        write(
            host,
            chat,
            "Test réussi : Le Collègue arrive bien jusqu'ici.",
        )?;
        Ok(format!("@{bot} répond, et t'a envoyé un message."))
    }

    fn status(&self, host: &dyn Host) -> Result<PluginStatus, BoxError> {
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
                text: format!("Relié à @{bot}"),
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
            text: format!("Ouvre @{bot} et appuie sur Démarrer"),
            url: format!("https://t.me/{bot}?start={code}"),
        })
    }

    fn receive(&self, host: &dyn Host) -> Result<Vec<String>, BoxError> {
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
                write(
                    host,
                    chat,
                    "C'est relié : ce que tu écris ici arrive dans Général.",
                )?;
            } else if linked != Some(chat) || start.is_some() {
                // Strangers get no answer.
            } else if text.is_empty() {
                write(host, chat, "Je ne sais lire que du texte pour l'instant.")?;
            } else {
                messages.push(text.to_owned());
            }
        }
        Ok(messages)
    }

    fn send(&self, host: &dyn Host, author: Option<&str>, text: &str) -> Result<(), BoxError> {
        let chat = linked_chat(host)?.ok_or("aucune conversation n'est reliée")?;
        match author {
            Some(author) => write(host, chat, &format!("{author} : {text}")),
            None => write(host, chat, text),
        }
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
        fn post(&self, url: &str, body: &Value) -> Result<Answer, BoxError> {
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

        fn load(&self, key: &str) -> Result<Option<String>, BoxError> {
            Ok(self.values.borrow().get(key).cloned())
        }

        fn save(&self, key: &str, value: &str) -> Result<(), BoxError> {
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
                "message": { "chat": { "id": chat, "type": kind }, "text": text },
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
        assert!(Telegram.send(&host, None, "Hi").is_err());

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
                .contains("que du texte")
        );

        Telegram.send(&host, Some("Ada"), "Salut").unwrap();
        assert_eq!(
            *host.sent.borrow().last().unwrap(),
            (7, "Ada : Salut".into())
        );
    }

    #[test]
    fn the_test_writes_only_once_linked() {
        let host = Fake::default();
        assert_eq!(Telegram.test(&host).unwrap(), "@ada_bot répond.");
        assert!(host.sent.borrow().is_empty());
        host.save(CHAT, "7").unwrap();
        assert!(Telegram.test(&host).unwrap().contains("message"));
        assert_eq!(host.sent.borrow().len(), 1);

        let host = Fake {
            refuses: true,
            ..Fake::default()
        };
        let error = Telegram.test(&host).unwrap_err().to_string();
        assert_eq!(error, "Telegram refuse la clé du bot");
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
