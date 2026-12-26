//! MCP: colleagues use the tools of any server that speaks this protocol, such as n8n or
//! GitHub.
//!
//! The first versions of the protocol start with a handshake, which opens a session.
//! Newer ones have none: they are tried if the handshake is refused.

use std::time::Duration;

use protocol::{SettingKind, Text};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::i18n::{problem, text};
use crate::{Host, Manifest, Plugin, Problem, Reply, Request, Setting, Tool};

const URL: &str = "{url}";
/// The last version with a handshake. Servers answer with the one that they prefer.
const WITH_HANDSHAKE: &str = "2025-11-25";
const WITHOUT_HANDSHAKE: &str = "2026-07-28";

const TIMEOUT: Duration = Duration::from_secs(20);
/// Tools can be slow, such as a workflow of n8n.
const TOOL_TIMEOUT: Duration = Duration::from_secs(120);

/// Where the tools are kept.
const TOOLS: &str = "tools";
const MAX_TOOLS: usize = 300;
/// How many answers a list of tools can be split in.
const MAX_PAGES: usize = 20;
/// Size of the longest description, in characters.
const MAX_DESCRIPTION: usize = 1500;
/// Size of the longest answer, in characters: agents don't see what is beyond 4000.
const MAX_ANSWER: usize = 3500;

/// Gives the tools of an MCP server.
#[derive(Debug, Clone, Copy)]
pub struct Mcp;

/// A tool, as the server describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Remote {
    name: String,
    #[serde(default, deserialize_with = "or_default")]
    description: String,
    /// The JSON schema of its input.
    #[serde(rename = "inputSchema", default)]
    schema: Value,
}

/// Null is the same as nothing.
fn or_default<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

/// An exchange with a server, for as long as a tool runs.
struct Session<'a> {
    host: &'a dyn Host,
    version: String,
    /// Whether there was a handshake.
    is_open: bool,
    id: Option<String>,
}

impl<'a> Session<'a> {
    fn open(host: &'a dyn Host) -> Result<Self, Problem> {
        let mut session = Self {
            host,
            version: WITH_HANDSHAKE.into(),
            is_open: true,
            id: None,
        };
        let params = json!({
            "protocolVersion": WITH_HANDSHAKE,
            "capabilities": {},
            "clientInfo": client(),
        });
        let reply = session.post(&message("initialize", params), None, TIMEOUT)?;
        check_access(&reply)?;
        let version = reply.body["result"]["protocolVersion"].as_str();
        let Some(version) = version.filter(|_| reply.status == 200) else {
            // Its answer to the next request will tell whether it speaks MCP.
            session.version = WITHOUT_HANDSHAKE.into();
            session.is_open = false;
            return Ok(session);
        };
        session.version = version.into();
        session.id = reply.session;
        let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        session.post(&ready, None, TIMEOUT)?;
        Ok(session)
    }

    fn post(&self, body: &Value, tool: Option<&str>, timeout: Duration) -> Result<Reply, Problem> {
        let mut headers = vec![("accept", "application/json, text/event-stream")];
        let method = body["method"].as_str().unwrap_or_default();
        if method != "initialize" {
            headers.push(("mcp-protocol-version", &self.version));
        }
        if let Some(id) = &self.id {
            headers.push(("mcp-session-id", id));
        }
        if !self.is_open {
            headers.push(("mcp-method", method));
            headers.extend(tool.map(|tool| ("mcp-name", tool)));
        }
        self.host.exchange(&Request {
            url: URL,
            headers: &headers,
            body: Some(body),
            timeout,
        })
    }

    /// Asks something, and returns its result.
    fn ask(&self, method: &str, mut params: Value, timeout: Duration) -> Result<Value, Problem> {
        if !self.is_open {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": self.version,
                "io.modelcontextprotocol/clientInfo": client(),
                "io.modelcontextprotocol/clientCapabilities": {},
            });
        }
        let body = message(method, params);
        let mut reply = self.post(&body, body["params"]["name"].as_str(), timeout)?;
        check_access(&reply)?;
        if let Some(reason) = reply.body["error"]["message"].as_str() {
            return Err(problem!("mcp-error-other", reason = cut(reason, 300)));
        }
        let result = reply.body["result"].take();
        if reply.status != 200 || !result.is_object() {
            return Err(problem!("mcp-error-unknown"));
        }
        if result["resultType"] == "input_required" {
            return Err(invalid("the server asks for more, which is not supported"));
        }
        Ok(result)
    }

    fn tools(&self) -> Result<Vec<Remote>, Problem> {
        let mut tools: Vec<Remote> = Vec::new();
        let mut params = json!({});
        for _ in 0..MAX_PAGES {
            let mut page = self.ask("tools/list", params, TIMEOUT)?;
            let Value::Array(found) = page["tools"].take() else {
                return Err(problem!("mcp-error-unknown"));
            };
            for tool in found {
                // One that can't be used must not hide the others.
                let Ok(mut tool) = serde_json::from_value::<Remote>(tool) else {
                    continue;
                };
                tool.description = cut(tool.description.trim(), MAX_DESCRIPTION);
                let is_valid = !tool.name.is_empty()
                    && tool.name.len() <= 128
                    && tool.name.bytes().all(|b| b.is_ascii_graphic())
                    // Some of the input would have to be sent in headers.
                    && (self.is_open || !tool.schema.to_string().contains("\"x-mcp-header\""));
                if is_valid && tools.iter().all(|known| known.name != tool.name) {
                    tools.push(tool);
                }
            }
            match page["nextCursor"].as_str() {
                Some(next) if tools.len() < MAX_TOOLS => params = json!({ "cursor": next }),
                _ => break,
            }
        }
        tools.truncate(MAX_TOOLS);
        Ok(tools)
    }
}

/// Servers may keep something for each session.
impl Drop for Session<'_> {
    fn drop(&mut self) {
        if let Some(id) = &self.id {
            // They may refuse, or forget it by themselves.
            let _ = self.host.exchange(&Request {
                url: URL,
                headers: &[
                    ("mcp-session-id", id),
                    ("mcp-protocol-version", &self.version),
                ],
                body: None,
                timeout: TIMEOUT,
            });
        }
    }
}

fn client() -> Value {
    json!({ "name": "le-collegue", "version": env!("CARGO_PKG_VERSION") })
}

/// Each exchange has a single one, so they can all have the same id.
fn message(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

fn check_access(reply: &Reply) -> Result<(), Problem> {
    match reply.status {
        401 | 403 => Err(problem!("mcp-error-token")),
        _ => Ok(()),
    }
}

/// An error for the agent, which is not shown as such to the human.
fn invalid(reason: &str) -> Problem {
    Problem(Text::untranslated(reason))
}

fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

/// The tools found the last time that the server was tested.
fn known(host: &dyn Host) -> Vec<Remote> {
    let kept = host.load(TOOLS).ok().flatten();
    kept.and_then(|kept| serde_json::from_str(&kept).ok())
        .unwrap_or_default()
}

/// Reads the input of a tool: a JSON object with all that it requires.
fn arguments(host: &dyn Host, tool: &str, input: &str) -> Result<Value, Problem> {
    let tools = known(host);
    let tool = tools
        .iter()
        .find(|known| known.name == tool)
        .ok_or_else(|| invalid("this tool does not exist anymore"))?;
    let arguments: Map<String, Value> = match input.trim() {
        "" => Map::new(),
        input => serde_json::from_str(input)
            .map_err(|error| invalid(&format!("the input is not a JSON object: {error}")))?,
    };
    let required = tool.schema["required"].as_array().into_iter().flatten();
    for name in required.filter_map(Value::as_str) {
        if !arguments.contains_key(name) {
            return Err(invalid(&format!("{name:?} is missing from the input")));
        }
    }
    Ok(arguments.into())
}

/// What a tool answers, as a text.
fn answer(result: &Value) -> String {
    let content = result["content"].as_array().into_iter().flatten();
    let parts: Vec<String> = content
        .map(|part| match part["type"].as_str().unwrap_or_default() {
            "text" => part["text"].as_str().unwrap_or_default().into(),
            "resource" if part["resource"]["text"].is_string() => {
                part["resource"]["text"].as_str().unwrap_or_default().into()
            }
            "resource_link" => format!(
                "{}: {}",
                part["name"].as_str().unwrap_or("link"),
                part["uri"].as_str().unwrap_or_default()
            ),
            kind => format!("[{kind}, which can't be shown]"),
        })
        .collect();
    let text = parts.join("\n\n");
    let text = match &result["structuredContent"] {
        Value::Null => text,
        data if text.trim().is_empty() => data.to_string(),
        _ => text,
    };
    if text.trim().is_empty() {
        return "(done, without any answer)".into();
    }
    match text.char_indices().nth(MAX_ANSWER) {
        Some((end, _)) => format!("{}\n[the rest is cut: ask for less]", &text[..end]),
        None => text,
    }
}

impl Plugin for Mcp {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "mcp".into(),
            name: "MCP".into(),
            description: text!("mcp-description"),
            hosts: Vec::new(),
            downloads: Vec::new(),
            site: Some("url".into()),
            mail: false,
            has_choice: true,
            settings: vec![
                Setting {
                    key: "url".into(),
                    label: text!("mcp-url"),
                    help: text!("mcp-url-help"),
                    kind: SettingKind::Text,
                    is_optional: false,
                },
                Setting {
                    key: "token".into(),
                    label: text!("mcp-token"),
                    help: text!("mcp-token-help"),
                    kind: SettingKind::Secret,
                    is_optional: true,
                },
            ],
            headers: vec![("authorization".into(), "Bearer {token}".into())],
            google: None,
        }
    }

    fn test(&self, host: &dyn Host) -> Result<Text, Problem> {
        let tools = Session::open(host)?.tools()?;
        // Nothing is kept while trying settings.
        let _ = host.save(TOOLS, &serde_json::to_string(&tools)?);
        Ok(text!("mcp-ready", count = tools.len()))
    }

    fn tools(&self, host: &dyn Host) -> Vec<Tool> {
        let tools = known(host).into_iter().map(|tool| Tool {
            description: tool.description,
            input: Some(tool.schema),
            name: tool.name,
            requires_approval: true,
        });
        tools.collect()
    }

    fn check(&self, host: &dyn Host, tool: &str, input: &str) -> Result<(), Problem> {
        arguments(host, tool, input).map(drop)
    }

    fn run(&self, host: &dyn Host, tool: &str, input: &str) -> Result<String, Problem> {
        let arguments = arguments(host, tool, input)?;
        let session = Session::open(host)?;
        let params = json!({ "name": tool, "arguments": arguments });
        let result = session.ask("tools/call", params, TOOL_TIMEOUT)?;
        let text = answer(&result);
        match result["isError"].as_bool() {
            Some(true) => Err(Problem(Text::untranslated(text))),
            _ => Ok(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::{Answer, File};

    /// A server with two pages of tools, with or without a handshake.
    struct Fake {
        has_handshake: bool,
        status: u16,
        /// The bodies received.
        asked: RefCell<Vec<Value>>,
        kept: RefCell<Option<String>>,
    }

    impl Fake {
        fn new(has_handshake: bool) -> Self {
            Self {
                has_handshake,
                status: 200,
                asked: RefCell::default(),
                kept: RefCell::default(),
            }
        }

        fn methods(&self) -> Vec<String> {
            let asked = self.asked.borrow();
            let methods = asked.iter().map(|body| body["method"].as_str());
            methods.map(|m| m.unwrap_or("DELETE").into()).collect()
        }
    }

    impl Host for Fake {
        fn exchange(&self, request: &Request<'_>) -> Result<Reply, Problem> {
            assert_eq!(request.url, "{url}");
            let headers = request.headers.iter();
            let headers: Vec<_> = headers
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect();
            let body = request.body.cloned().unwrap_or_default();
            let header = |name| headers.iter().find(|(n, _)| n == name).map(|(_, v)| &**v);
            let method = body["method"].as_str().unwrap_or_default().to_owned();
            let is_first = method == "initialize";
            if self.has_handshake {
                assert_eq!(header("mcp-session-id"), (!is_first).then_some("s1"));
                assert_eq!(header("mcp-method"), None);
                assert!(body["params"]["_meta"].is_null());
            } else if !is_first {
                assert_eq!(header("mcp-protocol-version"), Some(WITHOUT_HANDSHAKE));
                assert_eq!(header("mcp-method"), Some(method.as_str()));
                assert_eq!(header("mcp-name"), body["params"]["name"].as_str());
                assert!(body["params"]["_meta"].is_object());
            }
            self.asked.borrow_mut().push(body.clone());
            let mut status = self.status;
            let answer = match method.as_str() {
                _ if status == 404 => Value::Null,
                "initialize" if self.has_handshake => {
                    json!({ "result": { "protocolVersion": "2025-06-18" } })
                }
                "initialize" => {
                    status = status.max(400);
                    json!({ "error": { "code": -32022, "message": "unsupported" } })
                }
                "tools/list" if body["params"]["cursor"] == "2" => json!({ "result": { "tools": [
                    { "name": "wrong name" },
                    { "name": "list", "description": null },
                    { "name": "send.report", "description": "Again" },
                ] } }),
                "tools/list" => json!({ "result": { "nextCursor": "2", "tools": [
                    { "name": "send.report", "description": " Sends it ", "inputSchema": {
                        "type": "object", "required": ["to"]
                    } },
                    { "description": "no name" },
                ] } }),
                "tools/call" if body["params"]["name"] == "list" => json!({ "result": {
                    "isError": true, "content": [{ "type": "text", "text": "it is empty" }]
                } }),
                "tools/call" => json!({ "result": { "content": [
                    { "type": "text", "text": body["params"]["arguments"]["to"] },
                    { "type": "image", "data": "" },
                ] } }),
                _ => Value::Null,
            };
            Ok(Reply {
                status,
                body: answer,
                session: is_first.then(|| "s1".to_owned()),
            })
        }

        fn load(&self, _: &str) -> Result<Option<String>, Problem> {
            Ok(self.kept.borrow().clone())
        }

        fn save(&self, _: &str, value: &str) -> Result<(), Problem> {
            *self.kept.borrow_mut() = Some(value.into());
            Ok(())
        }

        fn get(&self, _: &str) -> Result<Answer, Problem> {
            panic!("nothing else is used")
        }

        fn post(&self, _: &str, _: &Value) -> Result<Answer, Problem> {
            panic!("nothing else is used")
        }

        fn upload(&self, _: &str, _: &[(&str, &str)], _: &File<'_>) -> Result<Answer, Problem> {
            panic!("nothing else is used")
        }

        fn file(&self, _: &str) -> Option<Vec<u8>> {
            None
        }

        fn account(&self) -> Result<String, Problem> {
            panic!("nothing else is used")
        }
    }

    #[test]
    fn tools_are_found_and_used_with_all_versions() {
        for has_handshake in [true, false] {
            let fake = Fake::new(has_handshake);
            assert!(Mcp.tools(&fake).is_empty());
            let ready = Mcp.test(&fake).unwrap();
            assert!(ready.get("en").contains('2'), "{ready:?}");
            let tools = Mcp.tools(&fake);
            let names: Vec<_> = tools.iter().map(|tool| tool.name.as_str()).collect();
            assert_eq!(names, ["send.report", "list"]);
            assert_eq!(tools[0].description, "Sends it");
            assert!(tools.iter().all(|tool| tool.requires_approval));

            fake.asked.borrow_mut().clear();
            let answer = Mcp.run(&fake, "send.report", r#"{"to":"ada"}"#).unwrap();
            assert_eq!(answer, "ada\n\n[image, which can't be shown]");
            let expected: &[_] = match has_handshake {
                true => &[
                    "initialize",
                    "notifications/initialized",
                    "tools/call",
                    "DELETE",
                ],
                false => &["initialize", "tools/call"],
            };
            assert_eq!(fake.methods(), expected);
            let failed = Mcp.run(&fake, "list", "").unwrap_err();
            assert_eq!(failed.to_string(), "it is empty");
        }
    }

    #[test]
    fn wrong_inputs_are_not_sent() {
        let fake = Fake::new(true);
        Mcp.test(&fake).unwrap();
        fake.asked.borrow_mut().clear();
        for (tool, input) in [
            ("send.report", ""),
            ("send.report", "{}"),
            ("send.report", "ada"),
            ("send.report", r#"["to"]"#),
            ("other", "{}"),
        ] {
            assert!(Mcp.check(&fake, tool, input).is_err(), "{input}");
            assert!(Mcp.run(&fake, tool, input).is_err(), "{input}");
        }
        Mcp.check(&fake, "send.report", r#"{"to":1}"#).unwrap();
        assert!(fake.methods().is_empty());
    }

    #[test]
    fn failures_are_explained() {
        for (status, expected) in [(401, "token"), (404, "address")] {
            let fake = Fake {
                status,
                ..Fake::new(false)
            };
            let error = Mcp.test(&fake).unwrap_err().to_string();
            assert!(error.contains(expected), "{status}: {error}");
            assert!(fake.kept.borrow().is_none());
        }
    }

    #[test]
    fn answers_are_texts() {
        let data = json!({ "content": [], "structuredContent": { "a": 1 } });
        assert_eq!(answer(&data), r#"{"a":1}"#);
        assert!(answer(&json!({})).contains("done"));
        let long = "é".repeat(5000);
        let long = answer(&json!({ "content": [{ "type": "text", "text": long }] }));
        assert!(long.ends_with("ask for less]") && long.chars().count() < 4000);
    }
}
