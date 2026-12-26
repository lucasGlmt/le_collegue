//! Translates between the types of the engine and those of the protocol, and
//! describes the parameters of the routes.

use protocol::{
    Action, Activity, Author, Channel, Entry, Event, Finding, JournalPage, Member, Mission,
    MissionStatus, Note, ProjectAction, Promise, PromiseChange, Report, Sprint, State, Step,
    StepStatus,
};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use crate::MissionView;
use crate::routes::timestamp;

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;

pub(in crate::routes) fn mission(view: &MissionView) -> Mission {
    let mission = &view.overview.mission;
    let request = view.pending_request().unwrap_or_default();

    Mission {
        id: mission.id(),
        colleague_id: mission.colleague_id(),
        objective: mission.objective().into(),
        status: status(mission.status()),
        state: match view.overview.state.clone() {
            engine::State::Ready => State::Ready,
            engine::State::Sleeping { until } => State::Sleeping {
                until: timestamp(until),
            },
            engine::State::AwaitingApproval { skill, input } => State::AwaitingApproval {
                request,
                skill,
                input,
            },
            engine::State::AwaitingAnswer { question } => {
                State::AwaitingAnswer { request, question }
            }
            engine::State::Idle => State::Idle,
            engine::State::Unassigned => State::Unassigned,
            engine::State::Inactive(_) => State::Inactive,
        },
        running: view.running,
        away: view.away,
        model: view.overview.model.clone(),
        journal_len: view.overview.journal_len,
        sprint: view.overview.sprint.as_ref().map(sprint),
        promises: (view.overview.promises.iter())
            .map(|promise| Promise {
                title: promise.title.clone(),
                due: timestamp(promise.due),
            })
            .collect(),
    }
}

fn sprint(sprint: &engine::Sprint) -> Sprint {
    let steps = sprint.steps().iter().map(|step| Step {
        title: step.title.clone(),
        status: match step.status {
            engine::StepStatus::Pending => StepStatus::Pending,
            engine::StepStatus::Active => StepStatus::Active,
            engine::StepStatus::Done => StepStatus::Done,
            engine::StepStatus::Stopped => StepStatus::Stopped,
        },
    });
    Sprint {
        number: sprint.number(),
        steps: steps.collect(),
    }
}

fn status(status: engine::MissionStatus) -> MissionStatus {
    match status {
        engine::MissionStatus::Draft => MissionStatus::Draft,
        engine::MissionStatus::Pending => MissionStatus::Pending,
        engine::MissionStatus::Active => MissionStatus::Active,
        engine::MissionStatus::Paused => MissionStatus::Paused,
        engine::MissionStatus::Completed => MissionStatus::Completed,
        engine::MissionStatus::Cancelled => MissionStatus::Cancelled,
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct Filter {
    /// Only missions with this status.
    status: Option<MissionStatus>,
    /// Only missions whose agent is in this state.
    #[param(inline)]
    state: Option<StateKind>,
}

/// The types of [`State`].
#[derive(Clone, Copy, PartialEq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum StateKind {
    Ready,
    Sleeping,
    AwaitingApproval,
    AwaitingAnswer,
    Idle,
    Unassigned,
    Inactive,
}

impl Filter {
    pub(super) fn accepts(&self, mission: &Mission) -> bool {
        let kind = match mission.state {
            State::Ready => StateKind::Ready,
            State::Sleeping { .. } => StateKind::Sleeping,
            State::AwaitingApproval { .. } => StateKind::AwaitingApproval,
            State::AwaitingAnswer { .. } => StateKind::AwaitingAnswer,
            State::Idle => StateKind::Idle,
            State::Unassigned => StateKind::Unassigned,
            State::Inactive => StateKind::Inactive,
        };
        self.status.is_none_or(|status| status == mission.status)
            && self.state.is_none_or(|state| state == kind)
    }
}

pub(super) fn action(action: Action) -> crate::Action {
    match action {
        Action::Submit => crate::Action::Submit,
        Action::Activate => crate::Action::Activate,
        Action::Pause => crate::Action::Pause,
        Action::Resume => crate::Action::Resume,
        Action::Cancel => crate::Action::Cancel,
        Action::Approve { request } => crate::Action::Approve { request },
        Action::Deny { request, reason } => crate::Action::Deny { request, reason },
        Action::Answer { request, answer } => crate::Action::Answer { request, answer },
        Action::Say { text } => crate::Action::Say {
            text,
            channel: engine::Channel::Private,
        },
        Action::SaveNote { title, text } => crate::Action::SaveNote { title, text },
        Action::DeleteNote { title } => crate::Action::DeleteNote { title },
    }
}

pub(super) fn note(title: &str, note: &engine::Note) -> Note {
    Note {
        title: title.into(),
        text: note.text.clone(),
        author: match note.author {
            engine::Author::Agent => Author::Agent,
            engine::Author::Human => Author::Human,
        },
        updated_at: timestamp(note.updated_at),
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(in crate::routes) struct Page {
    /// Position of the first entry, 0 being the oldest.
    #[serde(default)]
    from: usize,
    /// Maximum number of entries: 50 by default, 200 at most.
    limit: Option<usize>,
}

impl Page {
    /// The database has no bigger number, and there is nothing that far.
    pub(in crate::routes) fn from(&self) -> usize {
        self.from.min(i32::MAX as usize)
    }

    pub(in crate::routes) fn limit(&self) -> usize {
        self.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
    }
}

/// Expects one more entry than `limit` if there is a next page.
pub(super) fn journal_page(
    mut entries: Vec<engine::Entry>,
    from: usize,
    limit: usize,
) -> JournalPage {
    let next = (entries.len() > limit).then_some(from + limit);
    entries.truncate(limit);

    JournalPage {
        entries: entries
            .into_iter()
            .zip(from..)
            .map(|(entry, position)| Entry {
                position,
                at: timestamp(entry.at),
                event: event(entry.event),
            })
            .collect(),
        next,
    }
}

fn event(event: engine::Event) -> Event {
    use engine::Event as E;

    match event {
        E::SkillSucceeded {
            skill,
            input,
            output,
        } => Event::SkillSucceeded {
            skill,
            input,
            output,
        },
        E::SkillFailed {
            skill,
            input,
            error,
        } => Event::SkillFailed {
            skill,
            input,
            error,
        },
        E::ApprovalRequested { skill, input } => Event::ApprovalRequested { skill, input },
        E::ApprovalGranted { skill, input } => Event::ApprovalGranted { skill, input },
        E::ApprovalDenied {
            skill,
            input,
            reason,
        } => Event::ApprovalDenied {
            skill,
            input,
            reason,
        },
        E::HumanAsked { question } => Event::HumanAsked { question },
        E::HumanAnswered { question, answer } => Event::HumanAnswered { question, answer },
        E::HumanSaid {
            text,
            channel: from,
        } => Event::HumanSaid {
            text,
            channel: channel(from),
        },
        E::Requested { text } => Event::Requested { text },
        E::MissionReported {
            mission,
            objective,
            report: from,
        } => Event::MissionReported {
            mission,
            objective,
            report: report(from),
        },
        E::AgentSaid {
            text,
            channel: from,
        } => Event::AgentSaid {
            text,
            channel: channel(from),
        },
        E::NoteSaved { title, text } => Event::NoteSaved { title, text },
        E::NoteDeleted { title } => Event::NoteDeleted { title },
        E::NoteRejected { title, error } => Event::NoteRejected { title, error },
        E::SprintChanged { sprint: from } => Event::SprintChanged {
            sprint: sprint(&from),
        },
        E::PromiseChanged { title, change, .. } => Event::PromiseChanged {
            title,
            change: match change {
                engine::PromiseChange::Made => PromiseChange::Made,
                engine::PromiseChange::Kept => PromiseChange::Kept,
                engine::PromiseChange::Dropped => PromiseChange::Dropped,
            },
        },
        E::RoundStarted => Event::RoundStarted,
        E::ProjectOpened { project } => Event::ProjectOpened {
            project: project.id,
            name: project.name,
        },
        E::ProjectNoted { text } => Event::ProjectNoted { text },
        E::ReviewStarted { files } => Event::ReviewStarted { files },
        E::ReviewerRead {
            skill,
            input,
            output,
        } => Event::ReviewerRead {
            skill,
            input,
            output,
        },
        E::Reviewed { checks, findings } => Event::Reviewed {
            checks,
            findings: findings
                .into_iter()
                .map(|finding| Finding {
                    quote: finding.quote,
                    problem: finding.problem,
                    evidence: finding.evidence,
                })
                .collect(),
        },
        E::ReviewStopped { reason } => Event::ReviewStopped { reason },
        E::BrainFailed { error } => Event::BrainFailed { error },
        E::StepLimitReached => Event::StepLimitReached,
        E::OutOfBudget { until } => Event::OutOfBudget {
            until: timestamp(until),
        },
        E::Slept { until } => Event::Slept {
            until: timestamp(until),
        },
        E::Idled => Event::Idled,
        E::Followed { signals } => Event::Followed { signals },
        E::Signaled { signal, text } => Event::Signaled { signal, text },
        E::Assigned { colleague } => Event::Assigned { colleague },
        E::Unassigned => Event::Unassigned,
        E::Redefined { objective } => Event::Redefined { objective },
        E::Completed { summary } => Event::Completed { summary },
    }
}

pub(in crate::routes) fn activity(activity: engine::Activity, position: usize) -> Activity {
    Activity {
        position,
        at: timestamp(activity.at),
        mission: activity.mission,
        author: activity.author.map(|author| Member {
            id: author.id,
            name: author.name,
        }),
        action: project_action(activity.action),
    }
}

fn project_action(action: engine::project::Action) -> ProjectAction {
    use engine::project::Action as A;

    match action {
        A::Requested { text } => ProjectAction::Requested { text },
        A::Answered { question, answer } => ProjectAction::Answered { question, answer },
        A::Approved { skill, input } => ProjectAction::Approved { skill, input },
        A::Denied { skill, reason } => ProjectAction::Denied { skill, reason },
        A::Joined => ProjectAction::Joined,
        A::Planned { steps } => ProjectAction::Planned { steps },
        A::StepFinished { title } => ProjectAction::StepFinished { title },
        A::StepStopped { title } => ProjectAction::StepStopped { title },
        A::Used { skill, input } => ProjectAction::Used { skill, input },
        A::Failed {
            skill,
            input,
            error,
        } => ProjectAction::Failed {
            skill,
            input,
            error,
        },
        A::Asked { question } => ProjectAction::Asked { question },
        A::Said { text } => ProjectAction::Said { text },
        A::Noted { text } => ProjectAction::Noted { text },
        A::SentToReview { files } => ProjectAction::SentToReview { files },
        A::Reviewed { problems } => ProjectAction::Reviewed { problems },
        A::ReviewStopped { reason } => ProjectAction::ReviewStopped { reason },
        A::Completed { summary } => ProjectAction::Completed { summary },
    }
}

fn report(report: engine::Report) -> Report {
    use engine::Report as R;

    match report {
        R::Said { text } => Report::Said { text },
        R::Asked { question } => Report::Asked { question },
        R::NeedsApproval { skill } => Report::NeedsApproval { skill },
        R::Completed { summary } => Report::Completed { summary },
        R::Sprint { sprint: from } => Report::Sprint {
            sprint: sprint(&from),
        },
        R::OutOfBudget { until } => Report::OutOfBudget {
            until: timestamp(until),
        },
    }
}

fn channel(channel: engine::Channel) -> Channel {
    match channel {
        engine::Channel::Private => Channel::Private,
        engine::Channel::General => Channel::General,
    }
}
