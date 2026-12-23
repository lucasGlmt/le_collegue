//! What links the conversation of a colleague to its missions, so that the
//! human talks to one and the same person.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use engine::{BoxError, Event, Mission, MissionBrief, MissionStatus, Report, Skill, State};
use store::Store;
use uuid::Uuid;

use super::lock;
use super::worker::{Order, Worker};

/// The missions of a colleague, seen from its conversation.
#[derive(Clone)]
pub(super) struct OwnMissions {
    pub colleague: Uuid,
    pub store: Arc<Mutex<Store>>,
    /// Weak, as agents stop once the supervisor drops their worker.
    pub workers: Weak<Mutex<HashMap<Uuid, Worker>>>,
}

impl OwnMissions {
    /// Those that are not over.
    pub fn list(&self) -> Vec<MissionBrief> {
        let missions = lock(&self.store).missions().unwrap_or_else(|error| {
            tracing::error!(%error, "can't read the missions of a colleague");
            Vec::new()
        });
        let own = missions.into_iter().filter(|overview| {
            let mission = &overview.mission;
            mission.colleague_id() == Some(self.colleague)
                && !mission.is_conversation()
                && !mission.status().is_terminal()
        });
        own.map(|overview| MissionBrief {
            id: overview.mission.id(),
            objective: overview.mission.objective().into(),
            state: overview.state,
        })
        .collect()
    }

    /// `last` is the last request passed on, with its mission.
    fn run(&self, input: &str, last: &mut Option<(Uuid, String)>) -> Result<String, BoxError> {
        let (id, request) = input.trim().split_once('\n').unwrap_or((input.trim(), ""));
        let id: Uuid = id
            .trim()
            .parse()
            .map_err(|_| "the first line must be the id of the mission")?;
        let request = match request.trim() {
            "" => "Do it now.",
            request => request,
        };
        engine::check_message(request)?;

        let mission = self.list().into_iter().find(|mission| mission.id == id);
        match mission.ok_or("you have no such mission")?.state {
            State::Inactive(MissionStatus::Paused) => {
                return Err("the mission is paused: only the human can resume it".into());
            }
            State::Inactive(_) => {
                return Err("the mission is not started: only the human can start it".into());
            }
            State::AwaitingApproval { skill, .. } => {
                return Err(format!(
                    "the mission is waiting for the human to approve or deny {skill:?}, from \
                     the page of the mission"
                )
                .into());
            }
            State::Ready
                if last
                    .as_ref()
                    .is_some_and(|(mission, text)| *mission == id && text == request) =>
            {
                return Err("the mission is already doing this".into());
            }
            _ => {}
        }

        let workers = self.workers.upgrade().ok_or("agents are stopping")?;
        let handle = lock(&workers)
            .get(&id)
            .filter(|worker| worker.is_running())
            .map(Worker::handle);
        // Without waiting: it may be busy for long.
        drop(
            handle
                .ok_or("the mission has stopped because of an error")?
                .send(Order::Request(request.into())),
        );
        *last = Some((id, request.into()));
        Ok("started. It will tell the human the result itself, in this conversation: don't run it \
            again, and don't sleep to check on it"
            .into())
    }
}

/// Lets a colleague carry out one of its missions when the human asks for it.
pub(super) struct RunMission {
    missions: OwnMissions,
    /// The last request passed on, not to repeat it while it is carried out.
    last: Option<(Uuid, String)>,
}

impl RunMission {
    pub(super) fn new(missions: OwnMissions) -> Self {
        Self {
            missions,
            last: None,
        }
    }
}

impl Skill for RunMission {
    fn name(&self) -> &str {
        "run_mission"
    }

    fn description(&self) -> &str {
        "Wakes up one of your missions right now, to carry it out or to pass on what the human \
         says about it, such as the answer to its question. The first line of the input is the \
         id of the mission. The next ones are what the human asks, with all that is needed to \
         understand it without this conversation."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        self.missions.run(input, &mut self.last)
    }
}

/// What the human must know of what happened in a mission.
pub(super) fn report(event: &Event) -> Option<Report> {
    match event {
        Event::AgentSaid { text, .. } => Some(Report::Said { text: text.clone() }),
        Event::HumanAsked { question } => Some(Report::Asked {
            question: question.clone(),
        }),
        Event::ApprovalRequested { skill, .. } => Some(Report::NeedsApproval {
            skill: skill.clone(),
        }),
        Event::Completed { summary } => Some(Report::Completed {
            summary: summary.clone(),
        }),
        _ => None,
    }
}

/// Sends reports to the conversation of the colleague in charge of `mission`.
/// They are lost if the program stops right now, but not from the mission's
/// journal.
pub(super) fn send_reports(
    mission: &Mission,
    reports: Vec<Report>,
    store: &Mutex<Store>,
    workers: &Weak<Mutex<HashMap<Uuid, Worker>>>,
) {
    let (Some(colleague), Some(workers)) = (mission.colleague_id(), workers.upgrade()) else {
        return;
    };
    let missions = match lock(store).missions() {
        Ok(missions) => missions,
        Err(error) => {
            tracing::error!(%error, "can't report what a mission did");
            return;
        }
    };
    let conversation = missions
        .iter()
        .map(|overview| &overview.mission)
        .find(|m| m.is_conversation() && m.colleague_id() == Some(colleague));
    let handle = conversation.and_then(|m| lock(&workers).get(&m.id()).map(Worker::handle));
    if let Some(handle) = handle {
        for report in reports {
            drop(handle.send(Order::Report {
                mission: mission.id(),
                objective: mission.objective().into(),
                report,
            }));
        }
    }
}
