//! How the data is said to the human. Texts themselves are in `i18n`.

use crate::i18n::tr;
use crate::state::{Change, FileError, is_waiting};
use client::Error;
use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use protocol::{
    Action, Administration, Author, BudgetAlert, Entry, Event, Field, Leave, Mission,
    MissionStatus, Note, PluginStatus, ProjectAction, PromiseChange, Report, Spent, Sprint, State,
};
use uuid::Uuid;

pub fn status(status: MissionStatus) -> String {
    let status = match status {
        MissionStatus::Draft => "draft",
        MissionStatus::Pending => "pending",
        MissionStatus::Active => "active",
        MissionStatus::Paused => "paused",
        MissionStatus::Completed => "completed",
        MissionStatus::Cancelled => "cancelled",
    };
    tr!("status", status = status)
}

/// What the agent is doing, unless the status says it all.
pub fn state(mission: &Mission) -> Option<String> {
    let is_over = matches!(
        mission.status,
        MissionStatus::Completed | MissionStatus::Cancelled
    );
    if !mission.running && !is_over {
        return Some(tr!("state-stopped"));
    }
    // Its requests can still be replied to.
    if mission.away && !is_waiting(mission) {
        return Some(tr!("away"));
    }
    match &mission.state {
        State::Ready => Some(match mission.sprint.as_ref().and_then(step) {
            Some(step) => step,
            None => tr!("state-thinking"),
        }),
        State::Sleeping { until } => Some(tr!("state-sleeping", time = time(*until))),
        State::AwaitingApproval { .. } => Some(tr!("state-approval")),
        State::AwaitingAnswer { .. } => Some(tr!("state-answer")),
        State::Idle => Some(tr!("state-idle")),
        // Said where its colleague is named.
        State::Unassigned | State::Inactive => None,
    }
}

/// Which step of a sprint is being done.
fn step(sprint: &Sprint) -> Option<String> {
    let current = sprint.current()? + 1;
    Some(tr!(
        "sprint-step",
        step = current,
        count = sprint.steps.len()
    ))
}

/// What a colleague does while it is busy with a sprint.
pub fn busy(sprint: &Sprint) -> String {
    tr!("state-busy", step = step(sprint).unwrap_or_default())
}

/// Who is in charge of a mission, whose name is `None` if it is not known.
pub fn colleague(mission: &Mission, name: Option<&str>) -> String {
    match (mission.colleague_id, name) {
        (None, _) => tr!("no-colleague"),
        (Some(_), Some(name)) => name.into(),
        (Some(_), None) => tr!("unknown-colleague"),
    }
}

/// What a change of a mission did. `name` is the one of its new colleague.
pub fn changed(change: &Change, name: Option<&str>) -> String {
    let actions = match (change, name) {
        (Change::Assign(None), _) => return tr!("mission-unassigned"),
        (Change::Assign(Some(_)), Some(name)) => return tr!("mission-assigned-to", name = name),
        (Change::Assign(Some(_)), None) => return tr!("mission-assigned"),
        (Change::Trust { site, .. }, _) => return tr!("trusted", site = site.as_str()),
        (Change::Model(_), _) => return tr!("model-changed"),
        (Change::Act(actions), _) => actions,
    };
    match actions.last() {
        Some(Action::Activate) => tr!("mission-started"),
        Some(Action::Pause) => tr!("mission-paused"),
        Some(Action::Resume) => tr!("mission-resumed"),
        Some(Action::Cancel) => tr!("mission-stopped"),
        Some(Action::Approve { .. }) => tr!("approval-given"),
        Some(Action::Deny { .. }) => tr!("approval-denied"),
        Some(Action::Answer { .. }) => tr!("answer-sent"),
        _ => tr!("change-saved"),
    }
}

/// Who runs a model.
pub fn provider(id: &str) -> String {
    tr!("provider", id = id)
}

/// Names an account of a plugin.
pub fn account(plugin: &str, name: &str) -> String {
    match name {
        "" => plugin.into(),
        _ => tr!("account-named", plugin = plugin, name = name),
    }
}

/// Whether an account works.
pub fn plugin_status(status: &PluginStatus) -> String {
    let language = crate::i18n::language().code();
    match status {
        PluginStatus::Off => tr!("plugin-off"),
        PluginStatus::Starting => tr!("connecting"),
        PluginStatus::ToLink { text, .. } | PluginStatus::On { text } => text.get(language).into(),
        PluginStatus::Failed { error } => tr!("plugin-failed", reason = error.get(language)),
    }
}

/// A button to change the status, with the actions that it runs.
pub fn command(status: MissionStatus) -> Option<(String, Vec<Action>)> {
    match status {
        MissionStatus::Draft => Some((tr!("start"), vec![Action::Submit, Action::Activate])),
        MissionStatus::Pending => Some((tr!("start"), vec![Action::Activate])),
        MissionStatus::Active => Some((tr!("pause"), vec![Action::Pause])),
        MissionStatus::Paused => Some((tr!("resume"), vec![Action::Resume])),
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
        } => {
            let title = tr!("event-skill-succeeded", skill = self::skill(skill));
            (title, vec![input, output])
        }
        Event::SkillFailed {
            skill,
            input,
            error,
        } => {
            let title = tr!("event-skill-failed", skill = self::skill(skill));
            (title, vec![input, error])
        }
        Event::ApprovalRequested { skill, input } => {
            let title = tr!("event-approval-requested", skill = self::skill(skill));
            (title, vec![input])
        }
        Event::ApprovalGranted { skill, .. } => {
            let title = tr!("event-approval-granted", skill = self::skill(skill));
            (title, vec![])
        }
        Event::ApprovalDenied { skill, reason, .. } => {
            let title = tr!("event-approval-denied", skill = self::skill(skill));
            (title, vec![reason])
        }
        Event::HumanAsked { question } => (tr!("event-asked"), vec![question]),
        Event::HumanAnswered { answer, .. } => (tr!("event-answered"), vec![answer]),
        Event::HumanSaid { text, .. } => (tr!("event-human-said"), vec![text]),
        Event::Requested { text } => (tr!("event-requested"), vec![text]),
        Event::MissionReported {
            objective, report, ..
        } => {
            let mission = mission(objective);
            match report {
                Report::Sprint { sprint } => {
                    let sprint = self::sprint(sprint);
                    let title = tr!("event-mission-sprint", mission = mission, sprint = sprint);
                    (title, vec![])
                }
                Report::Said { text } => (mission, vec![text]),
                Report::Asked { question } => (mission, vec![question]),
                Report::NeedsApproval { skill } => {
                    let skill = self::skill(skill);
                    let title = tr!("event-mission-approval", mission = mission, skill = skill);
                    (title, vec![])
                }
                Report::Completed { summary } => {
                    let title = tr!("event-mission-completed", mission = mission);
                    (title, vec![summary])
                }
                Report::OutOfBudget { until } => {
                    let budget = out_of_budget(*until);
                    let title = tr!("event-mission-budget", mission = mission, budget = budget);
                    (title, vec![])
                }
            }
        }
        Event::AgentSaid { text, .. } => (tr!("event-agent-said"), vec![text]),
        Event::NoteSaved { title, text } => {
            (tr!("event-note-saved", title = title.as_str()), vec![text])
        }
        Event::NoteDeleted { title } => (tr!("event-note-deleted", title = title.as_str()), vec![]),
        Event::NoteRejected { title, error } => (
            tr!("event-note-rejected", title = title.as_str()),
            vec![error],
        ),
        Event::SprintChanged { sprint } => (self::sprint(sprint), vec![]),
        Event::PromiseChanged { title, change } => {
            let change = match change {
                PromiseChange::Made => "made",
                PromiseChange::Kept => "kept",
                PromiseChange::Dropped => "dropped",
            };
            let title = title.as_str();
            (tr!("event-promise", change = change, title = title), vec![])
        }
        Event::RoundStarted => (tr!("event-round"), vec![]),
        Event::ProjectOpened { name, .. } => {
            let title = tr!("event-project-opened", name = name.as_str());
            (title, vec![])
        }
        Event::ProjectNoted { text } => (tr!("event-project-noted"), vec![text]),
        Event::ReviewStarted { .. } => (tr!("event-review-started"), vec![]),
        Event::ReviewerRead { input, output, .. } => {
            (tr!("event-reviewer-read"), vec![input, output])
        }
        Event::Reviewed { findings, .. } => {
            let title = tr!("event-reviewed", count = findings.len());
            (title, findings.iter().map(|f| f.problem.as_str()).collect())
        }
        Event::ReviewStopped { reason } => (tr!("event-review-stopped"), vec![reason]),
        Event::BrainFailed { error } => (tr!("event-brain-failed"), vec![error]),
        Event::StepLimitReached => (tr!("event-step-limit"), vec![]),
        Event::OutOfBudget { until } => (out_of_budget(*until), vec![]),
        Event::Slept { until } => (tr!("event-slept", time = time(*until)), vec![]),
        Event::Idled => (tr!("event-idled"), vec![]),
        Event::Followed { signals } if signals.is_empty() => (tr!("event-unfollowed"), vec![]),
        Event::Followed { signals } => {
            let names: Vec<_> = signals.iter().map(|name| signal(name)).collect();
            let title = tr!("event-followed", signals = names.join(", "));
            (title, vec![])
        }
        Event::Signaled { signal, text } => {
            let title = tr!("event-signaled", signal = self::signal(signal));
            (title, vec![text])
        }
        Event::Assigned { colleague } => (tr!("event-assigned", name = colleague.as_str()), vec![]),
        Event::Unassigned => (tr!("event-unassigned"), vec![]),
        Event::Redefined { objective } => (tr!("event-redefined"), vec![objective]),
        Event::Completed { summary } => (tr!("event-completed"), vec![summary]),
    }
}

/// Where a sprint stands.
fn sprint(sprint: &Sprint) -> String {
    let (done, count) = (sprint.done(), sprint.steps.len());
    match sprint.current() {
        Some(current) => {
            let (step, title) = (current + 1, sprint.steps[current].title.as_str());
            tr!("event-sprint", step = step, count = count, title = title)
        }
        None if done == count => tr!("event-sprint-done"),
        None => tr!("event-sprint-stopped"),
    }
}

/// What the agent did, for someone who does not know its skills. The journal has
/// the details.
pub fn activity(event: &Event) -> String {
    match event {
        // Working is the usual case.
        Event::SkillSucceeded { skill, .. } => self::skill(skill),
        _ => self::event(event).0,
    }
}

/// On what a skill was used each time, one per line.
pub fn targets(entries: &[Entry]) -> String {
    let targets = entries.iter().filter_map(|entry| match &entry.event {
        Event::SkillSucceeded { input, .. } => {
            let lines = input.lines().map(str::trim).filter(|line| !line.is_empty());
            Some(cut(&lines.collect::<Vec<_>>().join(" · "), 160))
        }
        _ => None,
    });
    let targets: Vec<_> = targets.filter(|target| !target.is_empty()).collect();
    targets.join("\n")
}

/// Those that are not known here keep their name.
fn skill(name: &str) -> String {
    let (name, account) = of_account(name);
    with_account(tr!("skill", name = name), account)
}

fn signal(name: &str) -> String {
    let (name, account) = of_account(name);
    with_account(tr!("signal", name = name), account)
}

/// Splits the name of a skill or signal, which may end with its account.
fn of_account(name: &str) -> (&str, Option<&str>) {
    // Other services may use the same characters in their names.
    match name.rsplit_once("__") {
        Some((name, account)) => (name, Some(account)),
        None => (name, None),
    }
}

/// Adds the account to what a skill or signal does.
fn with_account(text: String, account: Option<&str>) -> String {
    match account {
        Some(account) => {
            let account = account.replace('_', " ");
            tr!("with-account", text = text, account = account)
        }
        None => text,
    }
}

/// Names a mission in a few words.
pub fn mission(objective: &str) -> String {
    tr!("mission-named", objective = shortened(objective))
}

fn shortened(objective: &str) -> String {
    cut(objective.lines().next().unwrap_or_default(), 50)
}

/// The start of a text that has more than `max` characters.
fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.into(),
    }
}

/// What a mission says in the channel of its colleague.
pub fn report(report: &Report) -> String {
    match report {
        Report::Said { text } => text.clone(),
        Report::Asked { question } => question.clone(),
        Report::Sprint { sprint } => self::sprint(sprint),
        Report::NeedsApproval { skill } => tr!("report-approval", skill = self::skill(skill)),
        Report::Completed { summary } => tr!("report-completed", summary = summary.as_str()),
        Report::OutOfBudget { until } => tr!("report-budget", time = time(*until)),
    }
}

/// Why a file could not be read or sent.
pub fn file_error(error: &FileError) -> String {
    match error {
        FileError::Api(error) => self::error(error),
        FileError::Disk(error) => error.to_string(),
    }
}

pub fn error(error: &Error) -> String {
    match error {
        Error::InvalidAddress(_) => tr!("error-invalid-address"),
        Error::Unreachable(_) => tr!("error-unreachable"),
        Error::Unauthorized => tr!("error-unauthorized"),
        Error::Plugin(reason) => {
            let language = crate::i18n::language().code();
            tr!("error-plugin", reason = reason.get(language))
        }
        Error::Incompatible { server, is_older } => {
            let (server, app) = (server.as_str(), client::VERSION);
            match is_older {
                true if server.is_empty() => tr!("incompatible-server-unknown", app = app),
                true => tr!("incompatible-server", server = server, app = app),
                false => tr!("incompatible-app", server = server, app = app),
            }
        }
        Error::Refused { code, message } => refused(code, message),
        Error::InvalidResponse(_) => tr!("error-invalid-response"),
    }
}

/// `message` is only shown if `code` is not known.
fn refused(code: &str, message: &str) -> String {
    tr!("error-refused", code = code, message = message)
}

fn out_of_budget(until: Timestamp) -> String {
    tr!("out-of-budget", time = time(until))
}

/// Dollars, from millionths.
pub fn money(micros: u64) -> String {
    match micros {
        1..10_000 => tr!("money-tiny"),
        _ => tr!("money", amount = amount(micros)),
    }
}

/// Says that the budget of the month is almost spent, or is spent.
pub fn budget_alert(alert: BudgetAlert) -> String {
    let (spent, monthly) = (money(alert.spent), money(alert.monthly));
    match alert.is_reached() {
        true => tr!("budget-reached", spent = spent, monthly = monthly),
        false => tr!("budget-near", spent = spent, monthly = monthly),
    }
}

/// Same as [`money`], as it is typed.
pub fn amount(micros: u64) -> String {
    let cents = micros.saturating_add(5_000) / 10_000;
    let separator = tr!("decimal-separator");
    format!("{}{separator}{:02}", cents / 100, cents % 100)
}

/// Reads dollars, as millionths. `None` if this is not an amount.
pub fn parse_amount(text: &str) -> Option<u64> {
    let text = text.trim_matches(['$', ' ']);
    let (dollars, cents) = text.split_once([',', '.']).unwrap_or((text, ""));
    let is_number = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    if dollars.is_empty() || !is_number(dollars) || !is_number(cents) || cents.len() > 2 {
        return None;
    }
    let cents: u64 = format!("{cents:0<2}").parse().ok()?;
    let dollars: u64 = dollars.parse().ok()?;
    dollars.checked_mul(1_000_000)?.checked_add(cents * 10_000)
}

pub fn requests(spent: &Spent) -> String {
    tr!("requests", count = spent.requests)
}

/// The settings of the server, each with its name.
pub fn setup(administration: &Administration) -> [(String, String); 5] {
    let setup = &administration.setup;
    let price = match setup.price {
        Some(price) => tr!(
            "setup-price-value",
            input = money(price.input),
            output = money(price.output)
        ),
        None => tr!("setup-price-unknown"),
    };
    let sites = match setup.web_sites.as_slice() {
        [] => tr!("setup-sites-none"),
        sites => sites.join(", "),
    };
    let model = format!("{} ({})", setup.model, provider(&setup.provider));
    [
        (tr!("setup-model"), model),
        (tr!("setup-price"), price),
        (tr!("setup-sites"), sites),
        (tr!("setup-version"), administration.version.clone()),
        (tr!("setup-app-version"), client::VERSION.into()),
    ]
}

/// What to do before using a new version of the app.
pub fn release_help(release: &client::Release, server: &str) -> String {
    match release.needs(server) {
        client::Needs::Nothing => tr!("release-ready"),
        client::Needs::NewerServer => tr!("release-server-first", server = server),
        client::Needs::CompatibleServer => tr!("release-incompatible", server = server),
    }
}

/// The same address without encryption, if it can be used through a VPN.
fn without_https(address: &str) -> Option<String> {
    let plain = format!("http://{}", address.strip_prefix("https://")?);
    client::Http::new(&plain, "").is_ok().then_some(plain)
}

/// Why an API can't be used.
pub fn connection(error: &Error, address: &str) -> String {
    match error {
        Error::InvalidAddress(_) => tr!("connection-invalid-address"),
        Error::Unreachable(_) if address.starts_with("https://") => match without_https(address) {
            Some(plain) => tr!(
                "connection-unreachable-vpn",
                address = address,
                plain = plain
            ),
            None => tr!("connection-unreachable", address = address),
        },
        Error::Unreachable(_) => tr!("connection-unreachable-local", address = address),
        Error::Unauthorized => tr!("connection-unauthorized"),
        Error::Refused { .. } | Error::Plugin(_) | Error::Incompatible { .. } => self::error(error),
        Error::InvalidResponse(_) => tr!("connection-invalid-response", address = address),
    }
}

/// Who wrote a note of a colleague, and when.
pub fn remembered(note: &Note, name: &str) -> String {
    let time = time(note.updated_at);
    match note.author {
        Author::Agent => tr!("noted-by", name = name, time = time),
        Author::Human => tr!("noted-by-you", time = time),
    }
}

/// Who wrote a note of a mission.
pub fn author(author: Author) -> String {
    match author {
        Author::Agent => tr!("note-author-agent"),
        Author::Human => tr!("note-author-human"),
    }
}

/// What the colleague of this name asks to approve: a title, and exactly what it is
/// about, with the name of each part if they are known. `objective` finds the one of a mission.
pub fn approval<'a>(
    name: Option<&str>,
    skill: &str,
    input: &'a str,
    objective: impl Fn(Uuid) -> Option<&'a str>,
) -> (String, Vec<Field>) {
    let name = name.map_or_else(|| tr!("a-colleague"), str::to_owned);
    let whole = input;
    let input = input.trim();
    let (id, text) = input.split_once('\n').unwrap_or((input, ""));
    let known = id.trim().parse().ok().and_then(objective);
    match (skill, known) {
        ("change_mission", Some(old)) => {
            let old = shortened(old);
            let title = tr!("approval-change-mission", name = name, mission = old);
            (title, unnamed(text.trim()))
        }
        ("resume_mission", Some(objective)) => {
            let title = tr!("approval-resume-mission", name = name);
            (title, unnamed(objective))
        }
        ("cancel_mission", Some(objective)) => {
            let title = tr!("approval-cancel-mission", name = name);
            (title, unnamed(objective))
        }
        _ => {
            let (skill, account) = of_account(skill);
            let title = tr!("approval", name = name, skill = skill);
            let fields = protocol::fields(skill, whole);
            let title = match account.map(|account| account.replace('_', " ")) {
                Some(account) => tr!("approval-account", account = account, text = title),
                None => title,
            };
            (title, fields.unwrap_or_else(|| unnamed(input)))
        }
    }
}

/// A text that is shown whole, as its title says what it is.
pub fn unnamed(text: &str) -> Vec<Field> {
    vec![Field {
        name: "",
        value: text.to_owned(),
        is_content: true,
    }]
}

/// The name of a part of a request.
pub fn field(name: &str) -> String {
    tr!("approval-field", field = name)
}

/// The value of a part of a request: only the reasons to close an issue are translated.
pub fn value(field: &Field) -> String {
    match field.name {
        "reason" => tr!("approval-reason", reason = field.value.replace(' ', "_")),
        _ => field.value.clone(),
    }
}

/// When something last changed, in a few characters.
pub fn when(at: Timestamp) -> String {
    let (day, today) = (
        at.to_zoned_datetime(TimeZone::system()).date(),
        ZonedDateTime::now().date(),
    );
    match day.tomorrow() {
        _ if day == today => hour(at),
        Ok(next) if next == today => tr!("yesterday"),
        _ => formatted(at, &tr!("date-format")),
    }
}

/// Same as [`when`], as a sentence.
pub fn changed_at(at: Timestamp) -> String {
    tr!("changed-at", when = when(at).to_lowercase())
}

/// The size of a file.
pub fn size(bytes: u64) -> String {
    const UNIT: u64 = 1_000;
    match bytes {
        0..UNIT => tr!("size-bytes", size = bytes),
        UNIT..1_000_000 => tr!("size-kilobytes", size = bytes.div_ceil(UNIT)),
        _ => {
            let tenths = bytes / 100_000;
            let size = format!("{}{}{}", tenths / 10, tr!("decimal-separator"), tenths % 10);
            tr!("size-megabytes", size = size)
        }
    }
}

/// What was done in a project, and about what.
pub fn project_action(action: &ProjectAction) -> (String, Option<String>) {
    use ProjectAction as A;

    let some = |text: &str| Some(text.to_owned()).filter(|text| !text.is_empty());
    let list = |lines: &[String]| some(&lines.join("\n"));
    match action {
        A::Requested { text } => (tr!("project-requested"), some(text)),
        A::Answered { question, answer } => (
            tr!("project-answered", question = question.as_str()),
            some(answer),
        ),
        A::Approved { skill: name, input } => (
            tr!("event-approval-granted", skill = skill(name)),
            some(input),
        ),
        A::Denied {
            skill: name,
            reason,
        } => (
            tr!("event-approval-denied", skill = skill(name)),
            some(reason),
        ),
        A::Joined => (tr!("project-joined"), None),
        A::Planned { steps } => (tr!("project-planned"), list(steps)),
        A::StepFinished { title } => (tr!("project-step-finished"), some(title)),
        A::StepStopped { title } => (tr!("project-step-stopped"), some(title)),
        A::Used { skill: name, input } => (tr!("project-used", name = name.as_str()), some(input)),
        A::Failed {
            skill: name, error, ..
        } => (tr!("event-skill-failed", skill = skill(name)), some(error)),
        A::Asked { question } => (tr!("event-asked"), some(question)),
        A::Said { text } => (tr!("project-said"), some(text)),
        A::Noted { text } => (tr!("event-project-noted"), some(text)),
        A::SentToReview { files } => (tr!("project-sent-to-review"), list(files)),
        A::Reviewed { problems } => (
            tr!("project-reviewed", count = problems.len()),
            list(problems),
        ),
        A::ReviewStopped { reason } => (tr!("event-review-stopped"), some(reason)),
        A::Completed { summary } => (tr!("event-completed"), some(summary)),
    }
}

pub fn hour(at: Timestamp) -> String {
    formatted(at, &tr!("hour-format"))
}

pub fn time(at: Timestamp) -> String {
    formatted(at, &tr!("time-format"))
}

/// The time where the human is.
fn formatted(at: Timestamp, format: &str) -> String {
    let at = at.to_zoned_datetime(TimeZone::system());
    // The format comes from a translation.
    jiff::fmt::strtime::format(format, &at).unwrap_or_else(|_| at.to_string())
}

/// To name a file.
pub fn file_time(at: Timestamp) -> String {
    formatted(at, "%Y-%m-%d %H.%M.%S")
}

/// When a colleague makes its daily round.
pub fn round(time: Option<Time>) -> String {
    match time {
        Some(time) => jiff::fmt::strtime::format(tr!("hour-format"), time)
            .unwrap_or_else(|_| time.to_string()),
        None => tr!("round-never"),
    }
}

/// Says that a colleague is on leave.
pub fn leave(leave: Leave) -> String {
    match leave.back {
        Some(back) => tr!("away-until", day = date(back)),
        None => tr!("away"),
    }
}

/// A day, inside a text.
pub fn date(date: Date) -> String {
    jiff::fmt::strtime::format(tr!("date-format"), date).unwrap_or_else(|_| date.to_string())
}

/// When a promise must be kept.
pub fn due(at: Timestamp, now: Timestamp) -> String {
    match at <= now {
        true => tr!("promise-late", time = time(at)),
        false => tr!("promise-due", time = time(at)),
    }
}

/// Names a day, seen from `today`.
pub fn day(day: Date, today: Date) -> String {
    if day == today {
        return tr!("today");
    }
    if day.tomorrow().is_ok_and(|next| next == today) {
        return tr!("yesterday");
    }
    let weekday = tr!("weekday", day = day.weekday().to_monday_one_offset());
    let month = tr!("month", month = day.month());
    let date = tr!("date", weekday = weekday, day = day.day(), month = month);
    match day.year() == today.year() {
        true => date,
        false => tr!("date-with-year", date = date, year = day.year()),
    }
}

/// The name of a colleague, even if it is not known.
pub fn name(name: Option<&str>) -> String {
    name.map_or_else(|| tr!("colleague"), str::to_owned)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::i18n::{Language, choose};

    /// Tests have their own language, English unless told otherwise.
    fn in_french() {
        choose(Some(Language::French)).unwrap();
    }

    #[test]
    fn incompatible_versions_tell_what_to_update() {
        let tell = |server: &str, is_older| {
            let server = server.into();
            connection(&Error::Incompatible { server, is_older }, "127.0.0.1:3000")
        };
        // In both languages.
        for (text, expected) in [
            (
                tell("0.9.0", true),
                ["Update the server", "Mettez le serveur"],
            ),
            (tell("", true), ["Update the server", "Mettez le serveur"]),
            (
                tell("9.0.0", false),
                ["Download the new app", "Téléchargez la nouvelle app"],
            ),
        ] {
            assert!(expected.iter().any(|it| text.contains(it)), "{text}");
            assert!(text.contains(client::VERSION), "{text}");
        }
    }

    #[test]
    fn missions_to_approve_are_named() {
        let id = Uuid::new_v4();
        let ask = |skill, input: &str| {
            let find = |other| (other == id).then_some("Trie les photos");
            let (title, fields) = approval(Some("Ada"), skill, input, find);
            let texts = fields.iter().map(|it| match it.name {
                "" => format!("|{}", it.value),
                name => format!("|{}={}", field(name), value(it)),
            });
            title + &texts.collect::<String>()
        };
        let created = ask("create_mission", "Lis\nles actus");
        assert!(created.starts_with("Ada suggests this new mission:"));
        assert!(created.ends_with("|Lis\nles actus"));
        let changed = ask("change_mission", &format!("{id}\nTrie\nles mails"));
        assert!(changed.contains("Trie les photos\""));
        assert!(changed.ends_with("|Trie\nles mails"));
        assert!(ask("cancel_mission", &id.to_string()).ends_with("|Trie les photos"));
        // Nothing is hidden when the mission is not known.
        let unknown = Uuid::new_v4().to_string();
        assert!(ask("cancel_mission", &unknown).ends_with(&format!("|{unknown}")));
        let mail = ask("send_mail", "To: a\nb");
        let other = ask("a_new_skill", "data");
        assert!(other.contains("a_new_skill") && other.ends_with("|data"));
        assert!(mail.starts_with("Ada asks to send this email:") && mail.ends_with("|To: a\nb"));
        // The parts of what is known are named, also for one of several accounts.
        let mail = ask("send_mail", "To: a@b.c\nSubject: Hi\n\nCc: d@e.f");
        assert!(
            mail.ends_with("|To=a@b.c|Subject=Hi|Text=Cc: d@e.f"),
            "{mail}"
        );
        let comment = ask("comment_issue", "a/b\n34\nHi");
        assert!(
            comment.ends_with("|Repository=a/b|Issue or pull request=34|Comment=Hi"),
            "{comment}"
        );
        let closed = ask("close_issue", "a/b\n34\nnot planned");
        assert!(
            closed.ends_with("this issue on GitHub:|Repository=a/b|Issue=34|Reason=Not planned"),
            "{closed}"
        );
    }

    #[test]
    fn days_are_named_from_today() {
        let today = date(2027, 1, 2);
        assert_eq!(day(today, today), "Today");
        assert_eq!(
            day(date(2026, 12, 23), today),
            "Wednesday, December 23, 2026"
        );
        in_french();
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
        assert_eq!(money(12_345_678), "$12.35");
        assert_eq!(parse_amount("$2.50"), Some(2_500_000));
        assert_eq!(parse_amount(&amount(2_500_000)), Some(2_500_000));
        in_french();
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

    #[test]
    fn sizes_are_short() {
        in_french();
        let shown = [0, 999, 1_001, 48_200, 999_999, 3_480_000].map(size);
        assert_eq!(
            shown,
            ["0 o", "999 o", "2 Ko", "49 Ko", "1000 Ko", "3,4 Mo"]
        );
    }

    #[test]
    fn times_follow_the_language() {
        let at: Timestamp = "2026-07-04T12:00:00Z".parse().unwrap();
        assert!(time(at).contains(", 2026 at "), "{}", time(at));
        in_french();
        assert!(time(at).contains("/07/2026 à "), "{}", time(at));
    }

    #[test]
    fn refusals_are_translated() {
        let refused = |code: &str| {
            error(&Error::Refused {
                code: code.into(),
                message: "details".into(),
            })
        };
        assert_eq!(refused("mission_over"), "This mission is over.");
        assert!(refused("a_new_one").ends_with("details"));
    }

    #[test]
    fn address_of_a_vpn_is_suggested() {
        let message = |address| connection(&Error::Unreachable(String::new()), address);
        assert!(message("https://10.8.0.1:4000").contains("http://10.8.0.1:4000"));
        for address in ["https://203.0.113.7:4000", "https://collegue.example.com"] {
            assert!(!message(address).contains("http://"), "{address}");
        }
    }
}
