use std::collections::BTreeMap;
use std::fmt;
use std::io::{BufRead, BufReader};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Time;
use protocol::{
    AccountDetails, Action, Administration, Assignment, AutoLeave, BlockedCommands, Budget, Cap,
    ClaimedCommand, Colleague, CommandClaim, CommandOutcome, Computer, Delivery, ErrorBody,
    FileMove, Folder, GeneralChannel, GeneralMessage, HistoryPage, Instructions, JournalPage,
    Leave, Mission, Model, ModelChoice, NewAccount, NewColleague, NewMessage, NewMission, Note,
    PluginTest, PluginValues, Project, ProjectName, ReadMark, Round, Text, ToolChoice, Update,
    Version,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use ureq::Body;
use ureq::http::{Response, StatusCode};
use uuid::Uuid;

use crate::{Api, Error, Updates, VERSION, check_domain, compatibility};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// Acting on a busy agent waits for the end of its current step: the API gives 5 minutes
/// to a model.
const TIMEOUT: Duration = Duration::from_secs(320);
/// A little more than what the API accepts to read.
const MAX_FILE_SIZE: u64 = 25 * 1024 * 1024;
/// Updates stop after this, and have to be asked again: a connection lost while
/// the computer slept is not noticed otherwise.
const UPDATES_TIMEOUT: Duration = Duration::from_secs(300);

/// A running API.
#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
    base: String,
    authorization: String,
}

/// Leaves the token out.
impl fmt::Debug for Http {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Http")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl Http {
    /// The API at `address`: `https://collegue.example.com`, or `127.0.0.1:3000`
    /// on this machine. `http://10.8.0.1:3000` is accepted for private IP addresses
    /// only: whoever writes it knows that a VPN encrypts. This does not connect to it.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidAddress`] if it is elsewhere without `https://`: the token
    /// would be readable on the network.
    pub fn new(address: &str, token: &str) -> Result<Self, Error> {
        let origin = origin(address)?;
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            // Both could send the token elsewhere.
            .max_redirects(0)
            .proxy(None)
            .build();
        Ok(Self {
            agent: config.into(),
            base: format!("{origin}/v1"),
            authorization: format!("Bearer {token}"),
        })
    }

    /// Checks that the API answers, accepts the token and has a compatible version, without
    /// waiting for long.
    ///
    /// # Errors
    ///
    /// Any [`Error`].
    pub fn check(&self) -> Result<(), Error> {
        let request = self
            .agent
            .get(format!("{}/version", self.base))
            .header("authorization", &self.authorization)
            .config()
            .timeout_global(Some(CHECK_TIMEOUT))
            .build();
        match read::<Version>(request.call()) {
            Ok(server) => compatibility::check(VERSION, &server.version),
            // It is older than this route.
            Err(Error::Refused { code, .. }) if code == "not_found" => Err(Error::Incompatible {
                server: String::new(),
                is_older: true,
            }),
            Err(error) => Err(error),
        }
    }

    /// Where a trusted site is changed.
    fn site(&self, domain: &str) -> Result<String, Error> {
        check_domain(domain)?;
        Ok(format!("{}/sites/{domain}", self.base))
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Error> {
        let request = self
            .agent
            .get(format!("{}{path}", self.base))
            .header("authorization", &self.authorization);
        read(request.call())
    }

    fn post<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T, Error> {
        let request = self
            .agent
            .post(format!("{}{path}", self.base))
            .header("authorization", &self.authorization);
        read(request.send_json(body))
    }

    /// Same as [`put`](Self::put), without anything in return.
    fn tell(&self, path: &str, body: &impl Serialize) -> Result<(), Error> {
        let request = self
            .agent
            .put(format!("{}{path}", self.base))
            .header("authorization", &self.authorization);
        check(request.send_json(body)).map(drop)
    }

    fn put<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T, Error> {
        let request = self
            .agent
            .put(format!("{}{path}", self.base))
            .header("authorization", &self.authorization);
        read(request.send_json(body))
    }
}

/// Checks where the token would be sent.
fn origin(address: &str) -> Result<String, Error> {
    let invalid = |reason: &str| Error::InvalidAddress(format!("{address:?} {reason}"));
    if let Some(host) = address.strip_prefix("https://") {
        let host = host.strip_suffix('/').unwrap_or(host);
        // Nothing but a domain or an IP address, and maybe a port.
        let is_host = |c: char| c.is_ascii_alphanumeric() || "-.:[]".contains(c);
        if host.is_empty() || !host.chars().all(is_host) {
            return Err(invalid("is not like https://collegue.example.com"));
        }
        return Ok(format!("https://{host}"));
    }
    if let Some(host) = address.strip_prefix("http://") {
        let host = host.strip_suffix('/').unwrap_or(host);
        return match host.parse::<SocketAddr>() {
            Ok(socket) if is_private(socket.ip()) => Ok(format!("http://{socket}")),
            _ => Err(invalid(
                "is not a private IP address with a port: use https://",
            )),
        };
    }
    let local: SocketAddr = address
        .parse()
        .map_err(|_| invalid("is neither like 127.0.0.1:3000 nor https://"))?;
    if !local.ip().is_loopback() {
        return Err(invalid("is not on this machine: use https://"));
    }
    Ok(format!("http://{local}"))
}

/// Whether an address can't be reached from the Internet, as those of VPNs.
fn is_private(ip: IpAddr) -> bool {
    match ip {
        // 100.64.0.0/10 is used by Tailscale among others.
        IpAddr::V4(ip) => {
            let [first, second, ..] = ip.octets();
            ip.is_private() || ip.is_loopback() || (first == 100 && second & 0xc0 == 64)
        }
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_loopback(),
    }
}

/// Reads the error of a response that is not a success.
fn check(response: Result<Response<Body>, ureq::Error>) -> Result<Response<Body>, Error> {
    let mut response = response.map_err(|error| Error::Unreachable(error.to_string()))?;
    let status = response.status();
    if status == StatusCode::UNAUTHORIZED {
        return Err(Error::Unauthorized);
    }
    if !status.is_success() {
        let ErrorBody {
            code,
            message,
            text,
        } = json(&mut response)?;
        return Err(match text {
            Some(text) => Error::Plugin(text),
            None => Error::Refused { code, message },
        });
    }
    Ok(response)
}

fn read<T: DeserializeOwned>(response: Result<Response<Body>, ureq::Error>) -> Result<T, Error> {
    json(&mut check(response)?)
}

fn json<T: DeserializeOwned>(response: &mut Response<Body>) -> Result<T, Error> {
    let status = response.status();
    let body = response.body_mut();
    body.read_json()
        .map_err(|error| Error::InvalidResponse(format!("{status}: {error}")))
}

impl Api for Http {
    fn colleagues(&self) -> Result<Vec<Colleague>, Error> {
        self.get("/colleagues")
    }

    fn create_colleague(
        &self,
        name: &str,
        instructions: &str,
        model: Option<&str>,
    ) -> Result<Colleague, Error> {
        let new = NewColleague {
            name: name.into(),
            instructions: instructions.into(),
            model: model.map(str::to_owned),
        };
        self.post("/colleagues", &new)
    }

    fn version(&self) -> Result<String, Error> {
        self.get::<Version>("/version").map(|it| it.version)
    }

    fn models(&self) -> Result<Vec<Model>, Error> {
        self.get("/models")
    }

    fn set_model(&self, colleague: Uuid, model: Option<&str>) -> Result<Colleague, Error> {
        let model = model.map(str::to_owned);
        let path = format!("/colleagues/{colleague}/model");
        self.put(&path, &ModelChoice { model })
    }

    fn set_mission_model(&self, id: Uuid, model: Option<&str>) -> Result<Mission, Error> {
        let model = model.map(str::to_owned);
        self.put(&format!("/missions/{id}/model"), &ModelChoice { model })
    }

    fn instruct(&self, id: Uuid, instructions: &str) -> Result<Colleague, Error> {
        let instructions = instructions.into();
        let path = format!("/colleagues/{id}/instructions");
        self.put(&path, &Instructions { instructions })
    }

    fn set_round(&self, id: Uuid, at: Option<Time>) -> Result<Colleague, Error> {
        self.put(&format!("/colleagues/{id}/round"), &Round { at })
    }

    fn set_leave(&self, id: Uuid, leave: Option<Leave>) -> Result<Colleague, Error> {
        let path = format!("/colleagues/{id}/leave");
        let Some(leave) = leave else {
            let request = self
                .agent
                .delete(format!("{}{path}", self.base))
                .header("authorization", &self.authorization);
            return read(request.call());
        };
        self.put(&path, &leave)
    }

    fn delete_colleague(&self, id: Uuid) -> Result<(), Error> {
        let request = self
            .agent
            .delete(format!("{}/colleagues/{id}", self.base))
            .header("authorization", &self.authorization);
        check(request.call()).map(drop)
    }

    fn missions(&self) -> Result<Vec<Mission>, Error> {
        self.get("/missions")
    }

    fn mission(&self, id: Uuid) -> Result<Mission, Error> {
        self.get(&format!("/missions/{id}"))
    }

    fn create_mission(
        &self,
        colleague: Uuid,
        objective: &str,
        model: Option<&str>,
    ) -> Result<Mission, Error> {
        let new = NewMission {
            colleague_id: colleague,
            objective: objective.into(),
            model: model.map(str::to_owned),
        };
        self.post("/missions", &new)
    }

    fn assign(&self, id: Uuid, colleague: Option<Uuid>) -> Result<Mission, Error> {
        let assignment = Assignment {
            colleague_id: colleague,
        };
        self.put(&format!("/missions/{id}/colleague"), &assignment)
    }

    fn journal(&self, id: Uuid, from: usize) -> Result<JournalPage, Error> {
        self.get(&format!("/missions/{id}/journal?from={from}"))
    }

    fn notes(&self, id: Uuid) -> Result<Vec<Note>, Error> {
        self.get(&format!("/missions/{id}/notes"))
    }

    fn general(&self) -> Result<Vec<GeneralMessage>, Error> {
        self.get("/general/messages")
    }

    fn general_channel(&self) -> Result<GeneralChannel, Error> {
        self.get("/general")
    }

    fn mark_general_read(&self, until: Timestamp) -> Result<(), Error> {
        self.post::<GeneralChannel>("/general/read", &ReadMark { until })
            .map(drop)
    }

    fn mark_read(&self, colleague: Uuid, until: Timestamp) -> Result<(), Error> {
        let path = format!("/colleagues/{colleague}/read");
        self.post::<Colleague>(&path, &ReadMark { until }).map(drop)
    }

    fn announce(&self, text: &str) -> Result<Delivery, Error> {
        let text = text.into();
        self.post("/general/messages", &NewMessage { text })
    }

    fn administration(&self) -> Result<Administration, Error> {
        self.get("/administration")
    }

    fn set_auto_leave(&self, days: Option<u32>) -> Result<(), Error> {
        self.put::<AutoLeave>("/administration/auto-leave", &AutoLeave { days })
            .map(drop)
    }

    fn set_budget(&self, budget: Budget) -> Result<(), Error> {
        self.put::<Budget>("/administration/budget", &budget)
            .map(drop)
    }

    fn block_commands(&self, commands: &[String]) -> Result<(), Error> {
        let commands = commands.to_vec();
        let blocked = BlockedCommands { commands };
        self.put::<BlockedCommands>("/administration/blocked-commands", &blocked)
            .map(drop)
    }

    fn offer_computer(&self, id: Uuid, computer: &Computer) -> Result<(), Error> {
        self.tell(&format!("/computers/{id}"), computer)
    }

    fn withdraw_computer(&self, id: Uuid) -> Result<(), Error> {
        let request = self
            .agent
            .delete(format!("{}/computers/{id}", self.base))
            .header("authorization", &self.authorization);
        check(request.call()).map(drop)
    }

    fn claim_command(&self, mission: Uuid, command: &str) -> Result<Option<Uuid>, Error> {
        let claim = CommandClaim {
            mission_id: mission,
            command: command.into(),
        };
        let claimed: ClaimedCommand = self.post("/computers/claims", &claim)?;
        Ok(claimed.id)
    }

    fn finish_command(&self, id: Uuid, outcome: &CommandOutcome) -> Result<(), Error> {
        self.tell(&format!("/computers/commands/{id}"), outcome)
    }

    fn set_cap(&self, colleague: Uuid, monthly: Option<u64>) -> Result<(), Error> {
        let path = format!("/colleagues/{colleague}/cap");
        self.put::<Cap>(&path, &Cap { monthly }).map(drop)
    }

    fn trust_site(&self, domain: &str) -> Result<(), Error> {
        let request = self
            .agent
            .put(self.site(domain)?)
            .header("authorization", &self.authorization);
        check(request.send_empty()).map(drop)
    }

    fn distrust_site(&self, domain: &str) -> Result<(), Error> {
        let request = self
            .agent
            .delete(self.site(domain)?)
            .header("authorization", &self.authorization);
        check(request.call()).map(drop)
    }

    fn set_up_plugin(&self, id: &str, values: &BTreeMap<String, String>) -> Result<(), Error> {
        let values = values.clone();
        let request = self
            .agent
            .put(format!("{}/plugins/{id}", self.base))
            .header("authorization", &self.authorization);
        check(request.send_json(PluginValues { values })).map(drop)
    }

    fn add_account(&self, plugin: &str, new: &NewAccount) -> Result<(), Error> {
        let request = self
            .agent
            .post(format!("{}/plugins/{plugin}/accounts", self.base))
            .header("authorization", &self.authorization);
        check(request.send_json(new)).map(drop)
    }

    fn change_account(&self, id: &str, new: &AccountDetails) -> Result<(), Error> {
        let request = self
            .agent
            .put(format!("{}/plugins/{id}/details", self.base))
            .header("authorization", &self.authorization);
        check(request.send_json(new)).map(drop)
    }

    fn choose_tools(&self, id: &str, new: &ToolChoice) -> Result<(), Error> {
        let request = self
            .agent
            .put(format!("{}/plugins/{id}/tools", self.base))
            .header("authorization", &self.authorization);
        check(request.send_json(new)).map(drop)
    }

    fn remove_plugin(&self, id: &str) -> Result<(), Error> {
        let request = self
            .agent
            .delete(format!("{}/plugins/{id}", self.base))
            .header("authorization", &self.authorization);
        check(request.call()).map(drop)
    }

    fn test_plugin(&self, id: &str, values: &BTreeMap<String, String>) -> Result<Text, Error> {
        let values = values.clone();
        let test: PluginTest =
            self.post(&format!("/plugins/{id}/test"), &PluginValues { values })?;
        Ok(test.text)
    }

    fn file(&self, path: &str) -> Result<Vec<u8>, Error> {
        let request = self
            .agent
            .get(format!("{}/files", self.base))
            .query("path", path)
            .header("authorization", &self.authorization);
        let mut response = check(request.call())?;
        let body = response.body_mut().with_config().limit(MAX_FILE_SIZE);
        body.read_to_vec()
            .map_err(|error| Error::Unreachable(error.to_string()))
    }

    fn folder(&self, path: &str) -> Result<Folder, Error> {
        let request = self
            .agent
            .get(format!("{}/workspace", self.base))
            .query("path", path)
            .header("authorization", &self.authorization);
        read(request.call())
    }

    fn projects(&self) -> Result<Vec<Project>, Error> {
        self.get("/projects")
    }

    fn project_history(&self, id: Uuid, from: usize) -> Result<HistoryPage, Error> {
        self.get(&format!("/projects/{id}/history?from={from}"))
    }

    fn create_project(&self, name: &str) -> Result<Project, Error> {
        self.post("/projects", &ProjectName { name: name.into() })
    }

    fn rename_project(&self, id: Uuid, name: &str) -> Result<Project, Error> {
        let name = ProjectName { name: name.into() };
        self.put(&format!("/projects/{id}/name"), &name)
    }

    fn delete_project(&self, id: Uuid, with_files: bool) -> Result<(), Error> {
        let request = self
            .agent
            .delete(format!("{}/projects/{id}?files={with_files}", self.base))
            .header("authorization", &self.authorization);
        check(request.call()).map(drop)
    }

    fn save_file(&self, path: &str, content: &[u8], replace: bool) -> Result<(), Error> {
        let request = self
            .agent
            .put(format!("{}/files", self.base))
            .query("path", path)
            .query("replace", replace.to_string())
            .header("authorization", &self.authorization)
            .content_type("application/octet-stream");
        check(request.send(content)).map(drop)
    }

    fn create_folder(&self, path: &str) -> Result<(), Error> {
        let request = self
            .agent
            .put(format!("{}/workspace", self.base))
            .query("path", path)
            .header("authorization", &self.authorization);
        check(request.send_empty()).map(drop)
    }

    fn move_file(&self, from: &str, to: &str) -> Result<(), Error> {
        let request = self
            .agent
            .post(format!("{}/files/move", self.base))
            .header("authorization", &self.authorization);
        let (from, to) = (from.into(), to.into());
        check(request.send_json(FileMove { from, to })).map(drop)
    }

    fn delete_file(&self, path: &str) -> Result<(), Error> {
        let request = self
            .agent
            .delete(format!("{}/files", self.base))
            .query("path", path)
            .header("authorization", &self.authorization);
        check(request.call()).map(drop)
    }

    fn updates(&self) -> Result<Updates, Error> {
        let request = self
            .agent
            .get(format!("{}/updates", self.base))
            .header("authorization", &self.authorization)
            .config()
            .timeout_global(Some(UPDATES_TIMEOUT))
            .build();
        let response = check(request.call())?;
        let lines = BufReader::new(response.into_body().into_reader()).lines();
        // Other lines are comments to keep the connection alive, or separators.
        // Unknown updates come from a newer version.
        Ok(Box::new(lines.map_while(Result::ok).filter_map(|line| {
            let data = line.strip_prefix("data:")?;
            Some(serde_json::from_str(data).unwrap_or(Update::Everything))
        })))
    }

    fn act(&self, id: Uuid, action: &Action) -> Result<Mission, Error> {
        self.post(&format!("/missions/{id}/actions"), action)
    }
}
