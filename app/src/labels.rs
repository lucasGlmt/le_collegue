//! All that is said in French about the data.

use crate::state::Change;
use client::Error;
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use protocol::{
    Action, Administration, Author, Event, MAX_INSTRUCTIONS, Mission, MissionStatus, Note, Plugin,
    PluginStatus, Report, Spent, State,
};
use uuid::Uuid;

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
        (Change::Trust { site, .. }, _) => return trusted(site),
        (Change::Act(actions), _) => actions,
    };
    match actions.last() {
        Some(Action::Activate) => "C'est démarré.",
        Some(Action::Pause) => "C'est en pause.",
        Some(Action::Resume) => "C'est reparti.",
        Some(Action::Cancel) => "Mission arrêtée.",
        Some(Action::Approve { .. }) => "Accord donné.",
        Some(Action::Deny { .. }) => "Accord refusé.",
        Some(Action::Answer { .. }) => "Réponse envoyée.",
        _ => "C'est fait.",
    }
    .into()
}

pub fn trusted(site: &str) -> String {
    format!("Tes collègues peuvent lire {site} sans demander.")
}

pub fn trust(site: &str) -> String {
    format!("Toujours autoriser {site}")
}

pub fn distrust(site: &str) -> String {
    format!("Tes collègues te demanderont à nouveau ton accord avant de lire {site}.")
}

/// Whether a plugin works, or its description if it is not used.
pub fn plugin(plugin: &Plugin) -> String {
    match &plugin.status {
        PluginStatus::Off => plugin.description.clone(),
        PluginStatus::Starting => "Connexion…".into(),
        PluginStatus::ToLink { text, .. } | PluginStatus::On { text } => text.clone(),
        PluginStatus::Failed { error } => format!("En panne, nouvel essai bientôt : {error}"),
    }
}

pub const REMOVE_PLUGIN: &str =
    "Sa configuration est effacée du serveur : il faudra la saisir à nouveau.";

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
            Report::OutOfBudget { until } => (
                format!("{} : {}", mission(objective), out_of_budget(*until)),
                vec![],
            ),
        },
        Event::AgentSaid { text, .. } => ("Message de l'agent".into(), vec![text]),
        Event::NoteSaved { title, text } => (format!("Note écrite : {title}"), vec![text]),
        Event::NoteDeleted { title } => (format!("Note supprimée : {title}"), vec![]),
        Event::NoteRejected { title, error } => (format!("Note refusée : {title}"), vec![error]),
        Event::BrainFailed { error } => ("Le LLM a échoué".into(), vec![error]),
        Event::StepLimitReached => ("Trop d'actions d'affilée : pause forcée".into(), vec![]),
        Event::OutOfBudget { until } => (out_of_budget(*until), vec![]),
        Event::Slept { until } => (format!("S'endort jusqu'au {}", time(*until)), vec![]),
        Event::Idled => ("Attend un message".into(), vec![]),
        Event::Assigned { colleague } => (format!("Confiée à {colleague}"), vec![]),
        Event::Unassigned => ("Retirée à son collègue".into(), vec![]),
        Event::Redefined { objective } => ("Nouvel objectif".into(), vec![objective]),
        Event::Completed { summary } => ("Mission terminée".into(), vec![summary]),
    }
}

/// What the agent did, for someone who does not know its skills. The journal has
/// the details.
pub fn activity(event: &Event) -> String {
    match event {
        Event::SkillSucceeded { skill, .. } => self::skill(skill).into(),
        Event::SkillFailed { skill, .. } => format!("Échec : {}", self::skill(skill)),
        Event::ApprovalRequested { skill, .. } => {
            format!("Accord demandé : {}", self::skill(skill))
        }
        Event::ApprovalGranted { skill, .. } => format!("Accord donné : {}", self::skill(skill)),
        Event::ApprovalDenied { skill, .. } => format!("Accord refusé : {}", self::skill(skill)),
        _ => self::event(event).0,
    }
}

/// Those that are not known here keep their name.
fn skill(name: &str) -> &str {
    match name {
        "list_files" => "Parcourir des fichiers",
        "read_file" => "Lire un fichier",
        "create_file" => "Créer un fichier",
        "replace_file" | "replace_own_file" => "Modifier un fichier",
        "list_mails" => "Parcourir les mails",
        "read_mail" => "Lire un mail",
        "notify_human" => "Envoyer une notification",
        "send_mail" => "Envoyer un mail",
        "read_web_page" | "read_trusted_page" => "Lire une page web",
        "run_mission" => "Lancer une mission",
        "create_mission" => "Créer une mission",
        "change_mission" => "Modifier une mission",
        "pause_mission" => "Mettre une mission en pause",
        "resume_mission" => "Reprendre une mission",
        "cancel_mission" => "Arrêter une mission",
        _ => name,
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
        Report::OutOfBudget { until } => format!(
            "J'ai atteint mon plafond de dépenses : je m'arrête jusqu'au {}. Tu peux le changer dans Administration.",
            time(*until)
        ),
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
        Error::InvalidAddress(_) => {
            "L'adresse de l'API est invalide. Hors de cette machine, elle doit commencer par https://.".into()
        },
        Error::Unreachable(_) => "L'API ne répond pas. Est-elle lancée ?".into(),
        Error::Unauthorized => "L'API refuse la clé privée : déconnecte-toi depuis Administration pour en changer.".into(),
        // Written for the human.
        Error::Refused { code, message } if code == "plugin_failed" => {
            format!("Ça ne marche pas : {message}.")
        }
        Error::Refused { message, .. } => format!("L'API a refusé : {message}"),
        Error::InvalidResponse(_) => {
            "Réponse incomprise : l'app et l'API n'ont peut-être pas la même version.".into()
        }
    }
}

fn out_of_budget(until: Timestamp) -> String {
    format!(
        "Plafond de dépenses atteint : arrêt jusqu'au {}",
        time(until)
    )
}

/// Dollars, from millionths.
pub fn money(micros: u64) -> String {
    match micros {
        1..10_000 => "moins de 0,01 $".into(),
        _ => format!("{} $", amount(micros)),
    }
}

/// Same as [`money`], as it is typed.
pub fn amount(micros: u64) -> String {
    let cents = micros.saturating_add(5_000) / 10_000;
    format!("{},{:02}", cents / 100, cents % 100)
}

/// Reads dollars, as millionths. `None` if this is not an amount.
pub fn parse_amount(text: &str) -> Option<u64> {
    let text = text.trim_end_matches('$').trim();
    let (dollars, cents) = text.split_once([',', '.']).unwrap_or((text, ""));
    let is_number = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    if dollars.is_empty() || !is_number(dollars) || !is_number(cents) || cents.len() > 2 {
        return None;
    }
    let cents: u64 = format!("{cents:0<2}").parse().ok()?;
    let dollars: u64 = dollars.parse().ok()?;
    dollars.checked_mul(1_000_000)?.checked_add(cents * 10_000)
}

pub const INVALID_AMOUNT: &str = "Écris un montant, comme 5 ou 2,50. Laisse vide pour l'enlever.";

pub const CAP_HELP: &str = "Pour sa conversation et toutes ses missions. Une fois ce montant atteint, il te prévient et s'arrête jusqu'au mois prochain. Laisse vide pour ne pas le limiter.";

pub const UNKNOWN_PRICE: &str = "Le prix du modèle n'est pas connu pour toutes les demandes : elles ne sont pas toutes comptées. Règle LLM_INPUT_PRICE et LLM_OUTPUT_PRICE sur le serveur.";

pub const SETUP_HELP: &str = "Ces réglages se changent dans le fichier .env du serveur. Les montants sont estimés d'après les prix du modèle, hors taxes : seule la facture du fournisseur fait foi.";

pub fn requests(spent: &Spent) -> String {
    match spent.requests {
        0 => "Aucune demande au modèle".into(),
        1 => "1 demande au modèle".into(),
        requests => format!("{requests} demandes au modèle"),
    }
}

/// The settings of the server, each with its name.
pub fn setup(administration: &Administration) -> [(&'static str, String); 5] {
    let setup = &administration.setup;
    let price = match setup.price {
        Some(price) => format!(
            "{} lus, {} écrits, par million de tokens",
            money(price.input),
            money(price.output)
        ),
        None => "Inconnu".into(),
    };
    let sites = match setup.web_sites.as_slice() {
        [] => "Aucun".into(),
        sites => sites.join(", "),
    };
    [
        ("Modèle", format!("{} ({})", setup.model, setup.provider)),
        ("Prix", price),
        ("Sites lus sans accord", sites),
        (
            "Adresse mail",
            setup.mail.clone().unwrap_or_else(|| "Aucune".into()),
        ),
        ("Version de l'API", administration.version.clone()),
    ]
}

/// Why an API can't be used.
pub fn connection(error: &Error, address: &str) -> String {
    match error {
        Error::InvalidAddress(_) => {
            "Cette adresse n'est pas utilisable. Écris-la comme collegue.example.com.".into()
        }
        Error::Unreachable(_) if address.starts_with("https://") => format!(
            "{address} ne répond pas. Vérifie l'adresse, ta connexion, et que ce serveur est bien en HTTPS avec un certificat reconnu."
        ),
        Error::Unreachable(_) => format!("{address} ne répond pas. L'API est-elle lancée ?"),
        Error::Unauthorized => "Le serveur refuse cette clé privée.".into(),
        Error::Refused { message, .. } => format!("Le serveur a refusé : {message}"),
        Error::InvalidResponse(_) => format!(
            "{address} répond, mais pas comme prévu : ce n'est pas l'API du Collègue, ou pas la même version."
        ),
    }
}

pub const ADDRESS_EXAMPLE: &str = "collegue.example.com";

pub const SIGN_OUT: &str = "La clé privée est retirée du trousseau : il faudra la saisir à nouveau. Tes collègues continuent de travailler sur le serveur.";

pub const KEYCHAIN_UNREADABLE: &str =
    "Le trousseau n'a pas pu être lu : saisis à nouveau ta connexion.";

pub const KEYCHAIN_UNWRITABLE: &str = "La connexion n'a pas pu être enregistrée dans le trousseau : il faudra la saisir au prochain lancement.";

pub const KEYCHAIN_KEPT: &str =
    "La clé privée n'a pas pu être retirée du trousseau : supprime « le-collegue » toi-même.";

pub const WRITE: &str = "Écris un message";

pub const MEMORY_HELP: &str = "Pris en compte dans votre conversation et dans toutes ses missions. Ce que tu lui dis de durable s'ajoute tout seul.";

pub fn knows_nothing(name: &str) -> String {
    format!("Rien pour l'instant. Dis à {name} ce qui compte pour toi, ou ajoute-le ici.")
}

pub fn note_help(name: &str) -> String {
    format!("{name} suivra ce que tu écris ici, sans pouvoir le changer.")
}

/// Who wrote a note of a colleague, and when.
pub fn remembered(note: &Note, name: &str) -> String {
    let time = time(note.updated_at);
    match note.author {
        Author::Agent => format!("Noté par {name} le {time}"),
        Author::Human => format!("Écrit par toi le {time}"),
    }
}

pub fn too_long(what: &str, max: usize) -> String {
    format!("{what} est trop long : {max} caractères au maximum.")
}

pub const OBJECTIVE_EXAMPLE: &str = "Chaque lundi à 9 h, résume-moi les actus du blog de Rust";

pub const OBJECTIVE_HELP: &str =
    "Ce qu'il doit faire et, si besoin, quand. Il s'y met tout de suite.";

pub const NOT_STARTED: &str =
    "La mission est créée, mais n'a pas pu démarrer : essaie depuis sa page.";

pub const CANCELLATION: &str =
    "C'est définitif : elle ne pourra pas reprendre. Son journal est gardé.";

pub const INSTRUCTIONS_EXAMPLE: &str = "Tu es comptable. Vérifie chaque chiffre deux fois.";

pub const INSTRUCTIONS_HELP: &str = "Facultatif. Qui il est et comment il travaille, partout. Pour une tâche à faire ou à répéter, crée plutôt une mission.";

pub fn instructions_too_long(length: usize) -> String {
    format!("Trop long : {length} caractères, pour {MAX_INSTRUCTIONS} au maximum.")
}

pub fn name_taken(name: &str) -> String {
    format!("{name} existe déjà.")
}

/// What the human is asked to approve: a title, and exactly what it is about.
/// `objective` finds the one of a mission.
pub fn approval<'a>(
    skill: &str,
    input: &'a str,
    objective: impl Fn(Uuid) -> Option<&'a str>,
) -> (String, &'a str) {
    let input = input.trim();
    if skill == "create_mission" {
        return ("Je te propose de démarrer cette mission :".into(), input);
    }
    let (id, text) = input.split_once('\n').unwrap_or((input, ""));
    let known = id.trim().parse().ok().and_then(objective);
    match (skill, known) {
        ("change_mission", Some(old)) => {
            let title = format!("{}\nJe te propose ce nouvel objectif :", mission(old));
            (title, text.trim())
        }
        ("resume_mission", Some(objective)) => ("Je reprends cette mission ?".into(), objective),
        ("cancel_mission", Some(objective)) => {
            ("J'arrête cette mission pour de bon ?".into(), objective)
        }
        _ => {
            let title = format!("L'agent veut utiliser {skill} avec exactement ceci :");
            (title, input)
        }
    }
}

pub fn hour(at: Timestamp) -> String {
    at.to_zoned_datetime(TimeZone::system())
        .strftime("%H:%M")
        .to_string()
}

/// Names a day, seen from `today`.
pub fn day(day: Date, today: Date) -> String {
    const DAYS: [&str; 7] = [
        "Lundi", "Mardi", "Mercredi", "Jeudi", "Vendredi", "Samedi", "Dimanche",
    ];
    const MONTHS: [&str; 12] = [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ];
    if day == today {
        return "Aujourd'hui".into();
    }
    if day.tomorrow().is_ok_and(|next| next == today) {
        return "Hier".into();
    }
    let name = DAYS[day.weekday().to_monday_zero_offset() as usize];
    let number = match day.day() {
        1 => "1er".into(),
        number => number.to_string(),
    };
    let month = MONTHS[day.month() as usize - 1];
    match day.year() == today.year() {
        true => format!("{name} {number} {month}"),
        false => format!("{name} {number} {month} {}", day.year()),
    }
}

pub fn time(time: Timestamp) -> String {
    let time = time.to_zoned_datetime(TimeZone::system());
    time.strftime("%d/%m/%Y à %H:%M").to_string()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn missions_to_approve_are_named() {
        let id = Uuid::new_v4();
        let ask = |skill, input: &str| {
            let find = |other| (other == id).then_some("Trie les photos");
            let (title, text) = approval(skill, input, find);
            format!("{title}|{text}")
        };
        let created = ask("create_mission", "Lis\nles actus");
        assert!(created.ends_with("|Lis\nles actus"));
        let changed = ask("change_mission", &format!("{id}\nTrie\nles mails"));
        assert!(changed.starts_with("Mission : Trie les photos\n"));
        assert!(changed.ends_with("|Trie\nles mails"));
        assert!(ask("cancel_mission", &id.to_string()).ends_with("|Trie les photos"));
        // Nothing is hidden when the mission is not known.
        let unknown = Uuid::new_v4().to_string();
        assert!(ask("cancel_mission", &unknown).ends_with(&format!("|{unknown}")));
        let mail = ask("send_mail", "To: a\nb");
        assert!(mail.contains("send_mail") && mail.ends_with("|To: a\nb"));
    }

    #[test]
    fn days_are_named_from_today() {
        let today = date(2027, 1, 2);
        assert_eq!(day(today, today), "Aujourd'hui");
        assert_eq!(day(date(2027, 1, 1), today), "Hier");
        assert_eq!(day(date(2026, 12, 23), today), "Mercredi 23 décembre 2026");
        assert_eq!(
            day(date(2027, 1, 1), date(2027, 3, 1)),
            "Vendredi 1er janvier"
        );
    }

    #[test]
    fn amounts_are_read_as_they_are_written() {
        assert_eq!(money(0), "0,00 $");
        assert_eq!(money(9_999), "moins de 0,01 $");
        assert_eq!(money(12_345_678), "12,35 $");
        for (text, expected) in [
            ("5", 5_000_000),
            ("2,5", 2_500_000),
            ("0.05 $", 50_000),
            ("0", 0),
        ] {
            assert_eq!(parse_amount(text), Some(expected), "{text}");
        }
        assert_eq!(parse_amount(&amount(2_500_000)), Some(2_500_000));
        for text in [
            "",
            "-1",
            "1,234",
            "un",
            "1 000",
            ",5",
            "99999999999999999999",
        ] {
            assert_eq!(parse_amount(text), None, "{text}");
        }
    }
}
