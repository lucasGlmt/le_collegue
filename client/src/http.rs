use std::fmt;
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::time::Duration;

use jiff::Timestamp;
use protocol::{
    Action, Assignment, Colleague, Delivery, ErrorBody, GeneralChannel, GeneralMessage,
    Instructions, JournalPage, Mission, NewColleague, NewMessage, NewMission, Note, ReadMark,
    Update,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use ureq::Body;
use ureq::http::{Response, StatusCode};
use uuid::Uuid;

use crate::{Api, Error, Updates};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Acting on a busy agent waits for the end of its current step.
const TIMEOUT: Duration = Duration::from_secs(120);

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
    /// The API listening at `address`, such as `127.0.0.1:3000`. This does not
    /// connect to it.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidAddress`] unless it is on this machine: as nothing is
    /// encrypted, the token would be readable on a network.
    pub fn new(address: &str, token: &str) -> Result<Self, Error> {
        let address: SocketAddr = address
            .parse()
            .map_err(|_| Error::InvalidAddress(address.into()))?;
        if !address.ip().is_loopback() {
            return Err(Error::InvalidAddress(format!("{address} is not local")));
        }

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
            base: format!("http://{address}/v1"),
            authorization: format!("Bearer {token}"),
        })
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

    fn put<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T, Error> {
        let request = self
            .agent
            .put(format!("{}{path}", self.base))
            .header("authorization", &self.authorization);
        read(request.send_json(body))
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
        let ErrorBody { code, message } = json(&mut response)?;
        return Err(Error::Refused { code, message });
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

    fn create_colleague(&self, name: &str, instructions: &str) -> Result<Colleague, Error> {
        let new = NewColleague {
            name: name.into(),
            instructions: instructions.into(),
        };
        self.post("/colleagues", &new)
    }

    fn instruct(&self, id: Uuid, instructions: &str) -> Result<Colleague, Error> {
        let instructions = instructions.into();
        let path = format!("/colleagues/{id}/instructions");
        self.put(&path, &Instructions { instructions })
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

    fn create_mission(&self, colleague: Uuid, objective: &str) -> Result<Mission, Error> {
        let new = NewMission {
            colleague_id: colleague,
            objective: objective.into(),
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

    fn general_unread(&self) -> Result<usize, Error> {
        let general: GeneralChannel = self.get("/general")?;
        Ok(general.unread)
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

    fn updates(&self) -> Result<Updates, Error> {
        let request = self
            .agent
            .get(format!("{}/updates", self.base))
            .header("authorization", &self.authorization)
            // It lasts until the API stops.
            .config()
            .timeout_global(None)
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
