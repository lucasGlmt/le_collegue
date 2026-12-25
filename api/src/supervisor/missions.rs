//! What links the conversation of a colleague to its missions, so that the
//! human talks to one and the same person.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, Weak};
use std::thread;
use std::time::Duration;

use engine::{
    BoxError, Event, Mission, MissionBrief, MissionStatus, Report, Skill, Snapshot, State,
};
use store::Store;
use uuid::Uuid;

use super::worker::{Order, Worker};
use super::{Action, Supervisor, lock};

/// The missions of a colleague, seen from its conversation.
#[derive(Clone)]
pub(super) struct OwnMissions {
    pub colleague: Uuid,
    pub conversation: Uuid,
    /// Weak, as agents stop once the supervisor is dropped.
    pub supervisor: Weak<Supervisor>,
}

impl OwnMissions {
    /// Those that are not over.
    pub fn list(&self) -> Vec<MissionBrief> {
        let Ok(supervisor) = self.supervisor() else {
            return Vec::new();
        };
        let missions = supervisor.store().missions().unwrap_or_else(|error| {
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
            sprint: overview.sprint,
        })
        .collect()
    }

    /// What the colleague can do with them.
    pub fn skills(&self) -> Vec<Box<dyn Skill>> {
        let changes = [
            Change::Create,
            Change::Redefine,
            Change::Pause,
            Change::Resume,
            Change::Cancel,
        ];
        let mut skills: Vec<Box<dyn Skill>> = vec![Box::new(RunMission {
            missions: self.clone(),
            last: None,
        })];
        skills.extend(changes.map(|change| {
            Box::new(ChangeMission {
                missions: self.clone(),
                change,
            }) as Box<dyn Skill>
        }));
        skills
    }

    fn supervisor(&self) -> Result<Arc<Supervisor>, BoxError> {
        Ok(self.supervisor.upgrade().ok_or("agents are stopping")?)
    }

    /// Reads an input whose first line is the id of a mission. Returns the
    /// mission and the other lines.
    fn parse<'a>(&self, input: &'a str) -> Result<(MissionBrief, &'a str), BoxError> {
        let (id, text) = input.trim().split_once('\n').unwrap_or((input.trim(), ""));
        let id: Uuid = id.trim().parse().map_err(
            |_| "the first line must be the id of one of your missions, this is only about them",
        )?;
        let mission = self.list().into_iter().find(|mission| mission.id == id);
        Ok((mission.ok_or("you have no such mission")?, text.trim()))
    }

    /// `last` is the last request passed on, with its mission.
    fn run(&self, input: &str, last: &mut Option<(Uuid, String)>) -> Result<String, BoxError> {
        let (mission, request) = self.parse(input)?;
        let id = mission.id;
        let request = match request {
            "" => "Do it now.",
            request => request,
        };
        engine::check_message(request)?;

        match mission.state {
            State::Inactive(MissionStatus::Paused) => {
                return Err("the mission is paused: resume it if the human wants it".into());
            }
            State::Inactive(_) => {
                return Err("the mission is not started: resume it if the human wants it".into());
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

        let handle = self
            .supervisor()?
            .workers()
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

    /// Creates a mission and starts it.
    fn create(&self, objective: &str) -> Result<Uuid, BoxError> {
        let supervisor = self.supervisor()?;
        let mut mission = Mission::new(self.colleague, objective)?;
        mission.submit()?;
        mission.activate()?;
        let id = mission.id();
        let _assigning = self.assigning(&supervisor)?;
        supervisor.add(Snapshot::new(mission, State::Ready, Vec::new()), None)?;
        Ok(id)
    }

    /// Makes sure that the colleague is not deleted meanwhile. Deleting it waits
    /// for the agent that calls this, which must thus not wait for the deletion.
    fn assigning<'a>(&self, supervisor: &'a Supervisor) -> Result<MutexGuard<'a, ()>, BoxError> {
        loop {
            if !supervisor.workers().contains_key(&self.conversation) {
                return Err("the colleague is being deleted, or agents are stopping".into());
            }
            match supervisor.assigning.try_lock() {
                Ok(guard) => return Ok(guard),
                Err(TryLockError::Poisoned(error)) => return Ok(error.into_inner()),
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(20)),
            }
        }
    }
}

/// Whether a skill changes the mission whose id is the first line of its input, and needs
/// an approval.
pub(super) fn changes(skill: &str) -> bool {
    ["change_mission", "resume_mission", "cancel_mission"].contains(&skill)
}

/// The name of [`RunMission`]. The first line of its input is the id of the mission.
pub(super) const RUN: &str = "run_mission";

/// Lets a colleague carry out one of its missions when the human asks for it.
struct RunMission {
    missions: OwnMissions,
    /// The last request passed on, not to repeat it while it is carried out.
    last: Option<(Uuid, String)>,
}

impl Skill for RunMission {
    fn name(&self) -> &str {
        RUN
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

/// How a colleague can change its missions.
#[derive(Clone, Copy)]
enum Change {
    Create,
    Redefine,
    Pause,
    Resume,
    Cancel,
}

/// Lets a colleague change its missions when the human asks for it.
struct ChangeMission {
    missions: OwnMissions,
    change: Change,
}

/// A valid [`Change`].
enum Plan {
    Create(String),
    Redefine(Uuid, String),
    Act(Uuid, Vec<Action>),
}

impl ChangeMission {
    fn plan(&self, input: &str) -> Result<Plan, BoxError> {
        if let Change::Create = self.change {
            let objective = input.trim();
            engine::check_message(objective)?;
            if self
                .missions
                .list()
                .iter()
                .any(|m| m.objective == objective)
            {
                return Err("you already have this mission".into());
            }
            return Ok(Plan::Create(objective.into()));
        }

        let (mission, objective) = self.missions.parse(input)?;
        let status = match mission.state {
            State::Inactive(status) => status,
            _ => MissionStatus::Active,
        };
        let actions = match (self.change, status) {
            (Change::Create | Change::Redefine, _) => {
                engine::check_message(objective)?;
                return Ok(Plan::Redefine(mission.id, objective.into()));
            }
            (Change::Pause, MissionStatus::Active) => vec![Action::Pause],
            (Change::Pause, _) => return Err("the mission is not in progress".into()),
            (Change::Resume, MissionStatus::Draft) => vec![Action::Submit, Action::Activate],
            (Change::Resume, MissionStatus::Pending) => vec![Action::Activate],
            (Change::Resume, MissionStatus::Paused) => vec![Action::Resume],
            (Change::Resume, _) => return Err("the mission is already in progress".into()),
            (Change::Cancel, _) => vec![Action::Cancel],
        };
        Ok(Plan::Act(mission.id, actions))
    }
}

impl Skill for ChangeMission {
    fn name(&self) -> &str {
        match self.change {
            Change::Create => "create_mission",
            Change::Redefine => "change_mission",
            Change::Pause => "pause_mission",
            Change::Resume => "resume_mission",
            Change::Cancel => "cancel_mission",
        }
    }

    fn description(&self) -> &str {
        match self.change {
            Change::Create => {
                "Gives yourself a new mission, started at once: a lasting or repeated task that you \
                 carry out on your own. The input is its objective, in the language of the human, \
                 who reads it to approve it. The mission does not see this conversation: write all \
                 that the human said and that it needs, such as what to do, when or how often, \
                 where to look, and what to tell them. Stay as short as \
                 what they said, and add no rule, limit or detail of your own."
            }
            Change::Redefine => {
                "Replaces the objective of one of your missions, for good. The first line of the \
                 input is the id of the mission. The next ones are the whole new objective, written \
                 as for a new mission: keep what does not change."
            }
            Change::Pause => {
                "Suspends one of your missions, until it is resumed. The input is its id."
            }
            Change::Resume => {
                "Resumes one of your missions that is paused, or starts it if it is not. The input \
                 is its id."
            }
            Change::Cancel => {
                "Ends one of your missions for good, when the human no longer wants it. To suspend \
                 it, pause it instead. The input is its id."
            }
        }
    }

    /// Except to pause, which can be undone and costs nothing.
    fn requires_approval(&self) -> bool {
        !matches!(self.change, Change::Pause)
    }

    fn check(&self, input: &str) -> Result<(), BoxError> {
        self.plan(input).map(drop)
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        let supervisor = self.missions.supervisor()?;
        // Again, as things may have changed since the approval was requested.
        match self.plan(input)? {
            Plan::Create(objective) => {
                let id = self.missions.create(&objective)?;
                Ok(format!(
                    "created and started, with the id {id}. It works on its own and tells the \
                     human what it finds: don't do its work here, and don't run it unless asked"
                ))
            }
            Plan::Redefine(id, objective) => {
                supervisor.order(id, Order::Redefine(objective))?;
                Ok("changed: the mission already follows its new objective".into())
            }
            Plan::Act(id, actions) => {
                for action in actions {
                    supervisor.act(id, action)?;
                }
                Ok("done".into())
            }
        }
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
        Event::SprintChanged { sprint } => Some(Report::Sprint {
            sprint: sprint.clone(),
        }),
        Event::OutOfBudget { until } => Some(Report::OutOfBudget { until: *until }),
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
