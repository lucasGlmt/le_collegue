//! All that is said in French about the data.

use client::Error;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::{Action, Author, Event, Mission, MissionStatus, State};

pub fn status(status: MissionStatus) -> &'static str {
    match status {
        MissionStatus::Draft => "Brouillon",
        MissionStatus::Pending => "Prête",
        MissionStatus::Active => "Active",
        MissionStatus::Paused => "En pause",
        MissionStatus::Completed => "Terminée",
        MissionStatus::Cancelled => "Annulée",
    }
}

/// What the agent is doing, unless the status says it all.
pub fn state(mission: &Mission) -> Option<String> {
    let is_over = matches!(
        mission.status,
        MissionStatus::Completed | MissionStatus::Cancelled
    );
    if !mission.running && !is_over {
        return Some("Arrêtée par une erreur, voir les logs de l'API".into());
    }
    match &mission.state {
        State::Ready => Some("Réfléchit…".into()),
        State::Sleeping { until } => Some(format!("Dort jusqu'au {}", time(*until))),
        State::AwaitingApproval { .. } => Some("Attend ton accord".into()),
        State::AwaitingAnswer { .. } => Some("Attend ta réponse".into()),
        State::Idle => Some("Attend un message".into()),
        State::Inactive => None,
    }
}

/// A button to change the status, with the actions that it runs.
pub fn command(status: MissionStatus) -> Option<(&'static str, Vec<Action>)> {
    match status {
        MissionStatus::Draft => Some(("Démarrer", vec![Action::Submit, Action::Activate])),
        MissionStatus::Pending => Some(("Démarrer", vec![Action::Activate])),
        MissionStatus::Active => Some(("Mettre en pause", vec![Action::Pause])),
        MissionStatus::Paused => Some(("Reprendre", vec![Action::Resume])),
        MissionStatus::Completed | MissionStatus::Cancelled => None,
    }
}

/// A title, and what it is about if there is something to say.
pub fn event(event: &Event) -> (String, Vec<&str>) {
    match event {
        Event::SkillSucceeded {
            skill,
            input,
            output,
        } => (format!("{skill} : réussi"), vec![input, output]),
        Event::SkillFailed {
            skill,
            input,
            error,
        } => (format!("{skill} : échec"), vec![input, error]),
        Event::ApprovalRequested { skill, input } => {
            (format!("{skill} : accord demandé"), vec![input])
        }
        Event::ApprovalGranted { skill, .. } => (format!("{skill} : accord donné"), vec![]),
        Event::ApprovalDenied { skill, reason, .. } => {
            (format!("{skill} : accord refusé"), vec![reason])
        }
        Event::HumanAsked { question } => ("Question posée".into(), vec![question]),
        Event::HumanAnswered { answer, .. } => ("Réponse reçue".into(), vec![answer]),
        Event::HumanSaid { text, .. } => ("Ton message".into(), vec![text]),
        Event::AgentSaid { text, .. } => ("Message de l'agent".into(), vec![text]),
        Event::NoteSaved { title, text } => (format!("Note écrite : {title}"), vec![text]),
        Event::NoteDeleted { title } => (format!("Note supprimée : {title}"), vec![]),
        Event::NoteRejected { title, error } => (format!("Note refusée : {title}"), vec![error]),
        Event::BrainFailed { error } => ("Le LLM a échoué".into(), vec![error]),
        Event::StepLimitReached => ("Trop d'actions d'affilée : pause forcée".into(), vec![]),
        Event::Slept { until } => (format!("S'endort jusqu'au {}", time(*until)), vec![]),
        Event::Idled => ("Attend un message".into(), vec![]),
        Event::Completed { summary } => ("Mission terminée".into(), vec![summary]),
    }
}

pub fn author(author: Author) -> &'static str {
    match author {
        Author::Agent => "l'agent",
        Author::Human => "toi",
    }
}

pub fn error(error: &Error) -> String {
    match error {
        Error::InvalidAddress(_) => "L'adresse de l'API est invalide.".into(),
        Error::Unreachable(_) => "L'API ne répond pas. Est-elle lancée ?".into(),
        Error::Unauthorized => "L'API refuse le jeton : vérifie API_TOKEN.".into(),
        Error::Refused { message, .. } => format!("L'API a refusé : {message}"),
        Error::InvalidResponse(_) => {
            "Réponse incomprise : l'app et l'API n'ont peut-être pas la même version.".into()
        }
    }
}

pub fn missions_link(waiting: usize) -> String {
    match waiting {
        0 => "Missions".into(),
        _ => format!("Missions ({waiting})"),
    }
}

pub const WRITE: &str = "Écris un message (Maj + Entrée pour aller à la ligne)";

pub fn approval(skill: &str) -> String {
    format!("L'agent veut utiliser {skill} avec exactement ceci :")
}

/// Without the date if it is today.
pub fn short_time(at: Timestamp) -> String {
    let local = |time: Timestamp| time.to_zoned_datetime(TimeZone::system());
    if local(at).date() == local(Timestamp::now()).date() {
        local(at).strftime("%H:%M").to_string()
    } else {
        time(at)
    }
}

pub fn time(time: Timestamp) -> String {
    let time = time.to_zoned_datetime(TimeZone::system());
    time.strftime("%d/%m/%Y à %H:%M").to_string()
}
