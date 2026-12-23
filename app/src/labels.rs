//! All that is said in French about the data.

use crate::state::Change;
use client::Error;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::{Action, Author, Event, MAX_INSTRUCTIONS, Mission, MissionStatus, Report, State};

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
        // Said where its colleague is named.
        State::Unassigned | State::Inactive => None,
    }
}

/// Who is in charge of a mission, whose name is `None` if it is not known.
pub fn colleague(mission: &Mission, name: Option<&str>) -> String {
    match (mission.colleague_id, name) {
        (None, _) => "Sans collègue".into(),
        (Some(_), Some(name)) => name.into(),
        (Some(_), None) => "Collègue inconnu".into(),
    }
}

/// What is lost, and what is not, by deleting a colleague in charge of `missions`
/// that are not over.
pub fn deletion(missions: usize) -> String {
    let missions = match missions {
        0 => String::new(),
        1 => " Sa mission en cours est gardée, en attente d'un autre collègue.".into(),
        _ => format!(
            " Ses {missions} missions en cours sont gardées, en attente d'un autre collègue."
        ),
    };
    format!("Votre conversation et ses messages dans Général seront effacés pour de bon.{missions}")
}

/// What a change of a mission did. `name` is the one of its new colleague.
pub fn changed(change: &Change, name: Option<&str>) -> String {
    let actions = match (change, name) {
        (Change::Assign(None), _) => return "La mission n'a plus de collègue.".into(),
        (Change::Assign(Some(_)), Some(name)) => return format!("Mission confiée à {name}."),
        (Change::Assign(Some(_)), None) => return "Mission confiée.".into(),
        (Change::Act(actions), _) => actions,
    };
    match actions.last() {
        Some(Action::Activate) => "C'est démarré.",
        Some(Action::Pause) => "C'est en pause.",
        Some(Action::Resume) => "C'est reparti.",
        Some(Action::Approve { .. }) => "Accord donné.",
        Some(Action::Deny { .. }) => "Accord refusé.",
        Some(Action::Answer { .. }) => "Réponse envoyée.",
        _ => "C'est fait.",
    }
    .into()
}

pub const UNHEARD: &str = "Personne n'a reçu ce message : aucun collègue concerné n'est actif.";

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
        Event::Requested { text } => ("Demandé dans la conversation".into(), vec![text]),
        Event::MissionReported {
            objective, report, ..
        } => match report {
            Report::Said { text } => (mission(objective), vec![text]),
            Report::Asked { question } => (mission(objective), vec![question]),
            Report::NeedsApproval { skill } => (
                format!("{} : accord demandé pour {skill}", mission(objective)),
                vec![],
            ),
            Report::Completed { summary } => {
                (format!("{} : terminée", mission(objective)), vec![summary])
            }
        },
        Event::AgentSaid { text, .. } => ("Message de l'agent".into(), vec![text]),
        Event::NoteSaved { title, text } => (format!("Note écrite : {title}"), vec![text]),
        Event::NoteDeleted { title } => (format!("Note supprimée : {title}"), vec![]),
        Event::NoteRejected { title, error } => (format!("Note refusée : {title}"), vec![error]),
        Event::BrainFailed { error } => ("Le LLM a échoué".into(), vec![error]),
        Event::StepLimitReached => ("Trop d'actions d'affilée : pause forcée".into(), vec![]),
        Event::Slept { until } => (format!("S'endort jusqu'au {}", time(*until)), vec![]),
        Event::Idled => ("Attend un message".into(), vec![]),
        Event::Assigned { colleague } => (format!("Confiée à {colleague}"), vec![]),
        Event::Unassigned => ("Retirée à son collègue".into(), vec![]),
        Event::Completed { summary } => ("Mission terminée".into(), vec![summary]),
    }
}

/// Names a mission in a few words.
pub fn mission(objective: &str) -> String {
    const MAX: usize = 50;
    let line = objective.lines().next().unwrap_or_default();
    match line.char_indices().nth(MAX) {
        Some((end, _)) => format!("Mission : {}…", line[..end].trim_end()),
        None => format!("Mission : {line}"),
    }
}

/// What a mission says in the channel of its colleague.
pub fn report(report: &Report) -> String {
    match report {
        Report::Said { text } => text.clone(),
        Report::Asked { question } => question.clone(),
        Report::NeedsApproval { skill } => {
            format!("J'ai besoin de ton accord pour utiliser {skill}.")
        }
        Report::Completed { summary } => format!("Mission terminée. {summary}"),
    }
}

pub fn conversation(name: &str) -> String {
    format!("Conversation avec {name}")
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

pub const INSTRUCTIONS_EXAMPLE: &str = "Tu es comptable. Vérifie chaque chiffre deux fois.";

pub const INSTRUCTIONS_HELP: &str = "Facultatif. Qui il est et comment il travaille, partout. Pour une tâche à faire ou à répéter, crée plutôt une mission.";

pub fn instructions_too_long(length: usize) -> String {
    format!("Trop long : {length} caractères, pour {MAX_INSTRUCTIONS} au maximum.")
}

pub fn name_taken(name: &str) -> String {
    format!("{name} existe déjà.")
}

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
