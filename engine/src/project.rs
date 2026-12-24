//! What several agents do together, and the history of who did what.
//!
//! The history is not written by agents: it is [deduced](trace) from their
//! journals, so that it can be trusted. Only [`Action::Noted`] is what they say.

use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::{Entry, Event, Mission, Sprint, StepStatus};

/// Longest name of a [`Project`], in characters.
pub const MAX_NAME: usize = 80;
/// Longest text in a history, in characters. What the human asks is never cut,
/// what comes from agents is.
pub const MAX_TEXT: usize = 300;

/// Why a project can't be opened or completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ProjectError {
    /// Its name can't be used.
    #[error("the name of a project must have between 1 and {MAX_NAME} characters, on one line")]
    InvalidName,
    /// There is nothing to write in its history.
    #[error("a note about a project can't be blank")]
    BlankNote,
    /// The agent works on none.
    #[error("no project is open")]
    NotOpen,
}

/// A piece of work, that any agent can take part in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Tells it from the others.
    pub id: Uuid,
    /// Names it, for the human and for agents.
    pub name: String,
}

impl Project {
    /// Creates a project.
    ///
    /// # Errors
    ///
    /// [`ProjectError::InvalidName`].
    pub fn new(name: &str) -> Result<Self, ProjectError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME || name.contains(char::is_control) {
            return Err(ProjectError::InvalidName);
        }
        Ok(Self {
            id: Uuid::new_v4(),
            name: name.into(),
        })
    }

    /// Whether this is its name, whatever the case.
    pub fn is_named(&self, name: &str) -> bool {
        key(&self.name) == key(name)
    }
}

/// What two names have in common if they are the same one, whatever the case.
pub fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Finds the projects that a text refers to, as in "Go on with /Report", whatever the
/// case. If several names fit at the same place, it is the longest.
pub fn referred<'a>(text: &str, projects: &'a [Project]) -> Vec<&'a Project> {
    let text = text.to_lowercase();
    let mut found: Vec<&Project> = Vec::new();
    for (start, _) in text.match_indices('/') {
        // Otherwise it is a path or an address.
        let before = text[..start].chars().next_back();
        if before.is_some_and(|before| before.is_alphanumeric() || "/.:~".contains(before)) {
            continue;
        }
        let rest = &text[start + 1..];
        let fits = |project: &&Project| {
            let rest = rest.strip_prefix(&project.name.to_lowercase());
            rest.is_some_and(|rest| {
                !rest.starts_with(|next: char| next.is_alphanumeric() || next == '/')
            })
        };
        let project = projects.iter().filter(fits).max_by_key(|it| it.name.len());
        found.extend(project.filter(|project| !found.contains(project)));
    }
    found
}

/// The project that an agent works on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenProject {
    /// Which one.
    pub project: Project,
    /// Path of the folder where its files go, if there is one.
    pub folder: Option<String>,
    /// Paths of the files that the human gave to explain things.
    pub resources: Vec<String>,
    /// How it started, then the end of its history.
    pub history: Vec<Activity>,
    /// How many activities are left out, after the first one.
    pub omitted: usize,
}

/// A colleague, as it was named when it acted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// See [`Colleague::id`](crate::Colleague::id). It may have been deleted since.
    pub id: Uuid,
    /// Its name.
    pub name: String,
}

/// A line of the history of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    /// When it happened.
    pub at: SystemTime,
    /// The mission or the conversation where it happened, which has the details.
    pub mission: Uuid,
    /// Who did it. `None` for the human.
    pub author: Option<Member>,
    /// What was done.
    pub action: Action,
}

/// What someone did in a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)] // Fields are self-explanatory.
pub enum Action {
    /// The human asked for something. These are their exact words.
    Requested { text: String },
    /// The human answered a question.
    Answered { question: String, answer: String },
    /// The human allowed a skill to run.
    Approved { skill: String, input: String },
    /// The human refused a skill.
    Denied { skill: String, reason: String },
    /// A colleague started to take part in the project.
    Joined,
    /// It cut its work into steps, or changed those that are left.
    Planned { steps: Vec<String> },
    /// It finished a step.
    StepFinished { title: String },
    /// It gave up its plan at this step.
    StepStopped { title: String },
    /// It ran a skill.
    Used { skill: String, input: String },
    /// It ran a skill, which failed.
    Failed {
        skill: String,
        input: String,
        error: String,
    },
    /// It asked a question to the human.
    Asked { question: String },
    /// It wrote to the human.
    Said { text: String },
    /// It explained something, such as a choice. This is only its opinion.
    Noted { text: String },
    /// It had these files reviewed.
    SentToReview { files: Vec<String> },
    /// The reviewer, not the colleague, found these problems. Empty if there are none.
    Reviewed { problems: Vec<String> },
    /// The review could not be done.
    ReviewStopped { reason: String },
    /// It ended its mission.
    Completed { summary: String },
}

impl Action {
    /// Whether the human did it.
    pub fn is_human(&self) -> bool {
        matches!(
            self,
            Self::Requested { .. }
                | Self::Answered { .. }
                | Self::Approved { .. }
                | Self::Denied { .. }
        )
    }
}

/// Something that happened in a project, found in the journal of a mission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trace {
    /// Id of the project.
    pub project: Uuid,
    /// When it happened.
    pub at: SystemTime,
    /// What was done.
    pub action: Action,
}

/// The project that is open at the end of a journal.
///
/// In a conversation, it is closed as soon as the agent waits for a message: what
/// the human says next may have nothing to do with it.
pub fn current(mission: &Mission, journal: &[Entry]) -> Option<Uuid> {
    let mut events = journal.iter().rev().map(|entry| &entry.event);
    events
        .find_map(|event| match event {
            Event::ProjectOpened { project } => Some(Some(project.id)),
            Event::Idled if mission.is_conversation() => Some(None),
            _ => None,
        })
        .flatten()
}

/// Finds what was done in projects since the entry `from` of a journal, oldest
/// first. What was done outside of any project is left out.
pub fn trace(mission: &Mission, journal: &[Entry], from: usize) -> Vec<Trace> {
    let mut traces = Vec::new();
    let mut open: Option<Uuid> = None;
    // Those where the current colleague was seen.
    let mut joined: Vec<Uuid> = Vec::new();
    // The last words of the human, and the projects that know them.
    let mut request: Option<(&str, SystemTime)> = None;
    let mut told: Vec<Uuid> = Vec::new();
    let mut sprint: Option<&Sprint> = None;

    for (position, entry) in journal.iter().enumerate() {
        let mut add = |project: Uuid, at: SystemTime, action: Action| {
            if position >= from {
                traces.push(Trace {
                    project,
                    at,
                    action,
                });
            }
        };
        let before = sprint;
        match &entry.event {
            Event::ProjectOpened { project } => {
                open = Some(project.id);
                if !told.contains(&project.id) {
                    told.push(project.id);
                    // The objective of a conversation was not written by the human.
                    let objective = (mission.objective(), entry.at);
                    let objective = (!mission.is_conversation()).then_some(objective);
                    if let Some((text, at)) = request.or(objective) {
                        add(project.id, at, Action::Requested { text: text.into() });
                    }
                }
                if !joined.contains(&project.id) {
                    joined.push(project.id);
                    add(project.id, entry.at, Action::Joined);
                }
                continue;
            }
            Event::HumanSaid { text, .. }
            | Event::Requested { text }
            | Event::Redefined { objective: text } => {
                request = Some((text, entry.at));
                told = open.into_iter().collect();
            }
            Event::SprintChanged { sprint: changed } => sprint = Some(changed),
            Event::Assigned { .. } => joined = open.into_iter().collect(),
            Event::Idled if mission.is_conversation() => open = None,
            _ => {}
        }
        if let Some(project) = open {
            for action in actions(&entry.event, before) {
                add(project, entry.at, action);
            }
        }
    }
    traces
}

/// What is worth telling others about an event. `before` is the last sprint.
fn actions(event: &Event, before: Option<&Sprint>) -> Vec<Action> {
    let action = match event {
        Event::SprintChanged { sprint } => return progress(sprint, before),
        Event::SkillSucceeded { skill, input, .. } => Action::Used {
            skill: skill.clone(),
            input: first_line(input),
        },
        Event::SkillFailed {
            skill,
            input,
            error,
        } => Action::Failed {
            skill: skill.clone(),
            input: first_line(input),
            error: short(error),
        },
        Event::ApprovalGranted { skill, input } => Action::Approved {
            skill: skill.clone(),
            input: first_line(input),
        },
        Event::ApprovalDenied { skill, reason, .. } => Action::Denied {
            skill: skill.clone(),
            reason: reason.clone(),
        },
        Event::HumanAsked { question } => Action::Asked {
            question: short(question),
        },
        Event::HumanAnswered { question, answer } => Action::Answered {
            question: short(question),
            answer: answer.clone(),
        },
        Event::HumanSaid { text, .. }
        | Event::Requested { text }
        | Event::Redefined { objective: text } => Action::Requested { text: text.clone() },
        Event::AgentSaid { text, .. } => Action::Said { text: short(text) },
        Event::ProjectNoted { text } => Action::Noted { text: short(text) },
        Event::ReviewStarted { files } => Action::SentToReview {
            files: files.clone(),
        },
        Event::Reviewed { findings, .. } => Action::Reviewed {
            problems: findings
                .iter()
                .map(|finding| short(&format!("{}: {}", finding.quote, finding.problem)))
                .collect(),
        },
        Event::ReviewStopped { reason } => Action::ReviewStopped {
            reason: short(reason),
        },
        Event::Assigned { .. } => Action::Joined,
        Event::Completed { summary } => Action::Completed {
            summary: short(summary),
        },
        // Inner workings of the agent, or already told another way.
        Event::ApprovalRequested { .. }
        | Event::ProjectOpened { .. }
        | Event::ReviewerRead { .. }
        | Event::MissionReported { .. }
        | Event::NoteSaved { .. }
        | Event::NoteDeleted { .. }
        | Event::NoteRejected { .. }
        | Event::BrainFailed { .. }
        | Event::StepLimitReached
        | Event::OutOfBudget { .. }
        | Event::Slept { .. }
        | Event::PromiseChanged { .. }
        | Event::RoundStarted
        | Event::Idled
        | Event::Followed { .. }
        | Event::Signaled { .. }
        | Event::Unassigned => return Vec::new(),
    };
    vec![action]
}

/// What changed in a sprint.
fn progress(sprint: &Sprint, before: Option<&Sprint>) -> Vec<Action> {
    let before = before.filter(|before| before.number() == sprint.number());
    let titles = |sprint: &Sprint| -> Vec<String> {
        let steps = sprint.steps().iter();
        steps.map(|step| step.title.clone()).collect()
    };
    let steps = titles(sprint);
    if before.map(titles).as_ref() != Some(&steps) {
        return vec![Action::Planned { steps }];
    }
    let old = before.map(Sprint::steps).unwrap_or_default();
    std::iter::zip(old, sprint.steps())
        .filter(|(old, new)| old.status != new.status)
        .filter_map(|(_, new)| {
            let title = new.title.clone();
            match new.status {
                StepStatus::Done => Some(Action::StepFinished { title }),
                StepStatus::Stopped => Some(Action::StepStopped { title }),
                StepStatus::Pending | StepStatus::Active => None,
            }
        })
        .collect()
}

/// Inputs start with what they are about, such as the path of a file.
fn first_line(input: &str) -> String {
    let input = input.trim();
    let line = input.lines().next().unwrap_or_default();
    match line.len() < input.len() {
        true => format!("{} …", short(line)),
        false => short(line),
    }
}

fn short(text: &str) -> String {
    match text.char_indices().nth(MAX_TEXT) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.into(),
    }
}
