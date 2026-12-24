//! Runs plugins: what the human writes with them goes to the general channel, and
//! what colleagues write there goes to them.
//!
//! A colleague can also notify the human in private. A reply goes to the conversation
//! with this colleague, whose answers are then sent back too, until the human writes
//! from the app. The same goes for those who got what the human wrote in the general
//! channel with a plugin: they may answer in private.
//!
//! Other plugins give tools to colleagues, who only see them once they are set up.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use ::plugins::{
    Answer, Body, File, Host, Incoming, Manifest, Messenger, Network, Outgoing, Plugin, Problem,
    Signal, Tool,
};
use engine::{BoxError, Channel, Event, MissionStatus, Report, SignalInfo, Skill, State};
use protocol::{PluginSetting, PluginStatus, Text, Update};
use serde_json::Value;
use store::Store;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use uuid::Uuid;

use super::{Action, ColleagueView, Supervisor, SupervisorError, lock, missions};

const MIN_PAUSE: Duration = Duration::from_secs(5);
const MAX_PAUSE: Duration = Duration::from_secs(60);
/// How often a pause checks whether the plugin is stopped.
const PAUSE_STEP: Duration = Duration::from_millis(200);
/// How often it is checked whether a colleague prepares a reply.
const WRITING_CHECK: Duration = Duration::from_millis(500);
/// How long before showing it again: a bit less than what plugins show it for.
const WRITING_PAUSE: Duration = Duration::from_secs(4);
/// How many messages are looked at to find the new ones.
const LAST_MESSAGES: usize = 200;
/// How many entries of a conversation are read at once.
const PAGE: usize = 100;
/// Length of what is recalled of a notification when the human replies to it.
const MAX_QUOTE: usize = 300;

/// Told to the human who wrote from a plugin.
fn unheard() -> Text {
    Text::untranslated("Message not delivered: no matching colleague is active.").with(
        "fr",
        "Message non distribué : aucun collègue concerné n'est actif.",
    )
}

/// Told to them too.
fn refused() -> Text {
    Text::untranslated("Message not delivered: it may be too long.")
        .with("fr", "Message non distribué : il est peut-être trop long.")
}

/// Told to them when a colleague that they write to from there is stuck.
fn needs_approval(author: &str) -> Text {
    Text::untranslated(format!("{author} needs your approval in the app.")).with(
        "fr",
        format!("{author} a besoin de votre accord dans l'app."),
    )
}

type Settings = BTreeMap<String, String>;

/// The plugins of the server.
pub(super) struct Plugins {
    all: Vec<Arc<dyn Plugin>>,
    network: Network,
    /// Those whose settings are filled in, by id.
    running: Mutex<HashMap<String, Arc<Runner>>>,
}

impl Plugins {
    pub(super) fn new(all: Vec<Arc<dyn Plugin>>) -> Self {
        Self {
            all,
            network: Network::default(),
            running: Mutex::default(),
        }
    }

    fn find(&self, id: &str) -> Result<&Arc<dyn Plugin>, SupervisorError> {
        self.all
            .iter()
            .find(|plugin| plugin.manifest().id == id)
            .ok_or_else(|| SupervisorError::UnknownPlugin(id.into()))
    }

    /// Asks all threads to stop, without waiting.
    pub(super) fn stop(&self) {
        for (_, runner) in lock(&self.running).drain() {
            runner.is_stopped.store(true, Ordering::Release);
        }
    }

    /// What the plugins that are set up look at.
    pub(super) fn watches(&self) -> Vec<PluginWatch> {
        let running = lock(&self.running);
        let mut watches = Vec::new();
        // Always in the same order.
        for plugin in &self.all {
            if let Some(runner) = running.get(&plugin.manifest().id) {
                watches.extend(plugin.signals().into_iter().map(|signal| PluginWatch {
                    runner: Arc::clone(runner),
                    signal,
                }));
            }
        }
        watches
    }

    /// Describes all plugins.
    pub(super) fn describe(&self) -> Vec<protocol::Plugin> {
        let running = lock(&self.running);
        let describe = |plugin: &Arc<dyn Plugin>| {
            let manifest = plugin.manifest();
            let status = match running.get(&manifest.id) {
                Some(runner) => lock(&runner.status).clone(),
                None => PluginStatus::Off,
            };
            protocol::Plugin {
                id: manifest.id,
                name: manifest.name,
                description: manifest.description,
                hosts: manifest.hosts,
                settings: manifest
                    .settings
                    .into_iter()
                    .map(|setting| PluginSetting {
                        key: setting.key,
                        label: setting.label,
                        help: setting.help,
                        kind: setting.kind,
                    })
                    .collect(),
                status,
            }
        };
        self.all.iter().map(describe).collect()
    }
}

impl Supervisor {
    /// Starts the plugins whose settings are filled in.
    pub(super) fn start_plugins(&self) -> Result<(), SupervisorError> {
        for plugin in &self.plugins.all {
            let manifest = plugin.manifest();
            let settings = self.store().plugin_settings(&manifest.id)?;
            // A new version may need something more.
            if check(&manifest, &settings).is_ok() {
                self.run_plugin(plugin, manifest, settings);
            }
        }
        Ok(())
    }

    /// Fills in the settings of a plugin and starts it. If it already ran, it
    /// starts again from nothing.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownPlugin`], [`SupervisorError::InvalidSettings`] or
    /// [`SupervisorError::Store`].
    pub fn set_up_plugin(&self, id: &str, values: Settings) -> Result<(), SupervisorError> {
        let plugin = self.plugins.find(id)?;
        let manifest = plugin.manifest();
        let values = trimmed(values);
        check(&manifest, &values)?;

        // One change at a time.
        let _changing = lock(&self.assigning);
        self.stop_plugin(id);
        self.store().save_plugin_settings(id, &values)?;
        self.run_plugin(plugin, manifest, values);
        self.publish(Update::Everything);
        Ok(())
    }

    /// Stops a plugin and forgets its settings. Does nothing if it has none.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownPlugin`] or [`SupervisorError::Store`].
    pub fn remove_plugin(&self, id: &str) -> Result<(), SupervisorError> {
        self.plugins.find(id)?;
        // One change at a time.
        let _changing = lock(&self.assigning);
        self.stop_plugin(id);
        self.store().save_plugin_settings(id, &Settings::new())?;
        self.publish(Update::Everything);
        Ok(())
    }

    /// Checks that a plugin works, and tells what it did: with these settings
    /// without keeping them, or with its own ones if there are none.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Plugin`] with the reason if it does not, or the same as
    /// [`set_up_plugin`](Self::set_up_plugin).
    pub fn test_plugin(&self, id: &str, values: Settings) -> Result<Text, SupervisorError> {
        let plugin = self.plugins.find(id)?;
        let manifest = plugin.manifest();
        let values = trimmed(values);
        let is_trial = !values.is_empty();
        let settings = if is_trial {
            values
        } else {
            self.store().plugin_settings(id)?
        };
        check(&manifest, &settings)?;
        let host = PluginHost {
            supervisor: self.itself.clone(),
            store: Arc::clone(&self.store),
            network: self.plugins.network.clone(),
            manifest,
            settings,
            // What was kept is about other settings.
            keeps: !is_trial,
            is_stopped: Arc::default(),
        };
        plugin.test(&host).map_err(SupervisorError::Plugin)
    }

    fn stop_plugin(&self, id: &str) {
        if let Some(runner) = lock(&self.plugins.running).remove(id) {
            // Locked so that nothing is saved after this.
            let _store = self.store();
            runner.is_stopped.store(true, Ordering::Release);
        }
    }

    fn run_plugin(&self, plugin: &Arc<dyn Plugin>, manifest: Manifest, settings: Settings) {
        // Already stopping.
        let Some(updates) = self.subscribe() else {
            return;
        };
        let id = manifest.id.clone();
        let is_stopped = Arc::new(AtomicBool::new(false));
        let runner = Arc::new(Runner {
            supervisor: self.itself.clone(),
            plugin: Arc::clone(plugin),
            status: Mutex::new(PluginStatus::Starting),
            followed: Mutex::default(),
            is_stopped: Arc::clone(&is_stopped),
            host: PluginHost {
                supervisor: self.itself.clone(),
                store: Arc::clone(&self.store),
                network: self.plugins.network.clone(),
                manifest,
                settings,
                keeps: true,
                is_stopped,
            },
        });
        let previous = lock(&self.plugins.running).insert(id, Arc::clone(&runner));
        if let Some(previous) = previous {
            previous.is_stopped.store(true, Ordering::Release);
        }

        if plugin.messenger().is_none() {
            thread::spawn(move || runner.make_ready());
            return;
        }
        let receiver = Arc::clone(&runner);
        thread::spawn(move || {
            if let Some(messenger) = receiver.plugin.messenger() {
                receiver.receive(messenger);
            }
        });
        let writer = Arc::clone(&runner);
        thread::spawn(move || {
            if let Some(messenger) = writer.plugin.messenger() {
                writer.show_writing(messenger);
            }
        });
        let started = SystemTime::now();
        thread::spawn(move || {
            if let Some(messenger) = runner.plugin.messenger() {
                runner.send(messenger, updates, started);
            }
        });
    }
}

fn trimmed(values: Settings) -> Settings {
    let trim = |(key, value): (String, String)| (key, value.trim().to_owned());
    values.into_iter().map(trim).collect()
}

/// Checks that nothing is missing, nor unknown.
fn check(manifest: &Manifest, settings: &Settings) -> Result<(), SupervisorError> {
    let is_known = |key: &String| manifest.settings.iter().any(|setting| setting.key == *key);
    if let Some(key) = settings.keys().find(|key| !is_known(key)) {
        return Err(SupervisorError::InvalidSettings(format!("unknown: {key}")));
    }
    for setting in &manifest.settings {
        if settings.get(&setting.key).is_none_or(String::is_empty) {
            let missing = format!("missing: {}", setting.key);
            return Err(SupervisorError::InvalidSettings(missing));
        }
    }
    Ok(())
}

/// A plugin at work. A messenger has three threads: one waits for messages, another
/// sends them, and the last one shows that some are coming.
struct Runner {
    supervisor: Weak<Supervisor>,
    plugin: Arc<dyn Plugin>,
    host: PluginHost,
    status: Mutex<PluginStatus>,
    /// The conversations where the human last wrote with this plugin, by id.
    followed: Mutex<HashMap<Uuid, Followed>>,
    is_stopped: Arc<AtomicBool>,
}

/// A conversation whose new messages are sent to the human.
struct Followed {
    colleague: Uuid,
    author: String,
    /// How many entries of its journal were read.
    seen: usize,
    /// What the human wrote with the plugin, and is not yet read in the journal.
    written: VecDeque<String>,
    /// The missions that were asked something since then, and did not answer yet.
    asked: HashSet<Uuid>,
    /// Whether the last message that the human wrote has no reply yet.
    is_unanswered: bool,
}

/// Something to send from a conversation.
enum News {
    Said(String),
    NeedsApproval,
}

/// What a private message is about, given back by plugins with the replies to it: the
/// colleague, and what it said if this is not in its conversation.
fn thread(colleague: Uuid, notice: Option<&str>) -> String {
    match notice {
        Some(notice) => format!("{colleague}\n{notice}"),
        None => colleague.to_string(),
    }
}

/// Reads a [`thread`], and recalls what the human replies to.
fn reply(thread: &str, text: &str) -> Option<(Uuid, String)> {
    let (colleague, notice) = thread.split_once('\n').unwrap_or((thread, ""));
    let colleague = colleague.parse().ok()?;
    if notice.is_empty() {
        return Some((colleague, text.to_owned()));
    }
    let mut quote: String = notice.chars().take(MAX_QUOTE).collect();
    if quote.len() < notice.len() {
        quote.push('…');
    }
    let quote = quote.trim().replace('\n', "\n> ");
    Some((colleague, format!("> {quote}\n\n{text}")))
}

impl Runner {
    fn is_stopped(&self) -> bool {
        self.is_stopped.load(Ordering::Acquire)
    }

    /// Checks that the plugin works, until it does.
    fn make_ready(&self) {
        let mut pause = MIN_PAUSE;
        while !self.is_stopped() {
            match self.plugin.test(&self.host) {
                Ok(text) => return self.set_status(PluginStatus::On { text }),
                Err(error) => {
                    self.failed(&error);
                    self.pause(&mut pause);
                }
            }
        }
    }

    fn receive(&self, messenger: &dyn Messenger) {
        let mut pause = MIN_PAUSE;
        while !self.is_stopped() {
            match self.receive_once(messenger) {
                Ok(()) => pause = MIN_PAUSE,
                Err(error) => {
                    self.failed(&error);
                    self.pause(&mut pause);
                }
            }
        }
    }

    fn receive_once(&self, messenger: &dyn Messenger) -> Result<(), Problem> {
        self.set_status(messenger.status(&self.host)?);
        for Incoming { text, thread } in messenger.receive(&self.host)? {
            let Some(supervisor) = self.supervisor.upgrade() else {
                return Ok(());
            };
            if self.is_stopped() {
                return Ok(());
            }
            let is_heard = match &thread {
                Some(thread) => self.hear_in_private(&supervisor, thread, &text),
                None => self.hear_in_general(&supervisor, &text),
            };
            let problem = match is_heard {
                Ok(true) => continue,
                Ok(false) => unheard(),
                Err(SupervisorError::Engine(_)) => refused(),
                Err(error) => return Err(error.into()),
            };
            messenger.tell(&self.host, &problem, thread.as_deref())?;
        }
        Ok(())
    }

    /// Writes to all colleagues, and follows the conversations of those who get it.
    /// Returns whether there are some.
    fn hear_in_general(
        &self,
        supervisor: &Supervisor,
        text: &str,
    ) -> Result<bool, SupervisorError> {
        engine::check_message(text)?;
        // Before writing: the answers may come at once.
        let recipients = supervisor.recipients(text)?;
        for view in &recipients {
            self.follow(view, text);
        }
        let heard = supervisor.announce(text).map(|(_, heard)| heard);
        for view in &recipients {
            let id = view.colleague.id();
            if !heard.as_ref().is_ok_and(|heard| heard.contains(&id)) {
                lock(&self.followed).remove(&view.conversation.overview.mission.id());
            }
        }
        Ok(!heard?.is_empty())
    }

    /// Follows a conversation, where the human is about to write this.
    fn follow(&self, view: &ColleagueView, written: &str) {
        let overview = &view.conversation.overview;
        lock(&self.followed)
            .entry(overview.mission.id())
            .or_insert_with(|| Followed {
                colleague: view.colleague.id(),
                author: view.colleague.name().to_owned(),
                seen: overview.journal_len,
                written: VecDeque::new(),
                asked: HashSet::new(),
                is_unanswered: false,
            })
            .written
            .push_back(written.to_owned());
    }

    /// Writes to a colleague in private, and follows the conversation from there.
    /// Returns whether it was heard.
    fn hear_in_private(
        &self,
        supervisor: &Supervisor,
        thread: &str,
        text: &str,
    ) -> Result<bool, SupervisorError> {
        let Some((colleague, text)) = reply(thread, text) else {
            return Ok(false);
        };
        engine::check_message(&text)?;
        let view = match supervisor.colleague(colleague) {
            Ok(view) => view,
            Err(SupervisorError::UnknownColleague(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        let overview = &view.conversation.overview;
        if overview.mission.status() != MissionStatus::Active || !view.conversation.running {
            return Ok(false);
        }

        // Before writing: the answer may come at once.
        let id = overview.mission.id();
        self.follow(&view, &text);
        let say = Action::Say {
            text,
            channel: Channel::Private,
        };
        match supervisor.act(id, say) {
            Ok(_) => Ok(true),
            Err(error) => {
                lock(&self.followed).remove(&id);
                match error {
                    SupervisorError::AgentStopped | SupervisorError::MissionOver(_) => Ok(false),
                    error => Err(error),
                }
            }
        }
    }

    /// Sends what is new in a conversation, if it is followed.
    fn relay(&self, messenger: &dyn Messenger, conversation: Uuid) {
        while let Some((colleague, author, news)) = self.news(conversation) {
            let thread = thread(colleague, None);
            for news in news {
                self.insist(|| match &news {
                    News::Said(text) => {
                        let message = Outgoing {
                            author: &author,
                            text,
                            thread: Some(&thread),
                        };
                        messenger.send(&self.host, &message)
                    }
                    News::NeedsApproval => {
                        let text = needs_approval(&author);
                        messenger.tell(&self.host, &text, Some(&thread))
                    }
                });
            }
        }
    }

    /// The colleague of a conversation, its name, and what is new there. `None` once
    /// there is nothing more.
    fn news(&self, conversation: Uuid) -> Option<(Uuid, String, Vec<News>)> {
        let mut followed = lock(&self.followed);
        let known = followed.get_mut(&conversation)?;
        let supervisor = self.supervisor.upgrade()?;
        let entries = match supervisor.journal(conversation, known.seen, PAGE) {
            Ok(entries) => entries,
            Err(error) => {
                // Its colleague may be deleted.
                tracing::debug!(%error, "a conversation is not followed anymore");
                followed.remove(&conversation);
                return None;
            }
        };
        if entries.is_empty() {
            return None;
        }
        known.seen += entries.len();
        let (colleague, author) = (known.colleague, known.author.clone());

        let mut news = Vec::new();
        for entry in entries {
            if matches!(
                entry.event,
                Event::AgentSaid { .. } | Event::Idled | Event::Slept { .. }
            ) {
                // Resting without a word is an answer too.
                known.is_unanswered = false;
            }
            match entry.event {
                Event::AgentSaid {
                    text,
                    channel: Channel::Private,
                }
                | Event::HumanAsked { question: text } => news.push(News::Said(text)),
                Event::ApprovalRequested { .. } => news.push(News::NeedsApproval),
                Event::SkillSucceeded { skill, input, .. } if skill == missions::RUN => {
                    let mission = input.lines().next().unwrap_or_default();
                    known.asked.extend(mission.trim().parse::<Uuid>());
                }
                // What they say otherwise stays in the app: they can notify the human.
                Event::MissionReported {
                    mission, report, ..
                } if known.asked.contains(&mission) => {
                    let answer = match report {
                        Report::Said { text }
                        | Report::Asked { question: text }
                        | Report::Completed { summary: text } => text,
                        Report::NeedsApproval { .. } => {
                            news.push(News::NeedsApproval);
                            continue;
                        }
                        Report::OutOfBudget { .. } | Report::Sprint { .. } => continue,
                    };
                    known.asked.remove(&mission);
                    news.push(News::Said(answer));
                }
                Event::HumanSaid { text, .. } => {
                    if known.written.front() != Some(&text) {
                        // The human is back in the app.
                        followed.remove(&conversation);
                        break;
                    }
                    known.written.pop_front();
                    known.is_unanswered = true;
                }
                _ => {}
            }
        }
        Some((colleague, author, news))
    }

    /// Shows that a colleague is writing while it prepares a reply.
    fn show_writing(&self, messenger: &dyn Messenger) {
        let mut shown: Option<Instant> = None;
        while !self.is_stopped() {
            thread::sleep(WRITING_CHECK);
            if shown.is_some_and(|shown| shown.elapsed() < WRITING_PAUSE) || !self.is_replying() {
                continue;
            }
            if let Err(error) = messenger.show_writing(&self.host) {
                tracing::debug!(%error, "can't show that a colleague is writing");
            }
            shown = Some(Instant::now());
        }
    }

    /// Whether a colleague, or a mission that it asked, works on a reply to what the
    /// human wrote with the plugin.
    fn is_replying(&self) -> bool {
        let mut concerned = Vec::new();
        for (conversation, known) in &*lock(&self.followed) {
            concerned.extend(known.is_unanswered.then_some(*conversation));
            concerned.extend(&known.asked);
        }
        if concerned.is_empty() {
            return false;
        }
        let Some(supervisor) = self.supervisor.upgrade() else {
            return false;
        };
        concerned.into_iter().any(|id| {
            supervisor
                .mission(id)
                .is_ok_and(|view| view.running && view.overview.state == State::Ready)
        })
    }

    /// Sends what colleagues write from now on.
    fn send(&self, messenger: &dyn Messenger, mut updates: Receiver<Update>, started: SystemTime) {
        // By time and author: a message may be older than one already sent, if its
        // author was slower.
        let mut seen = HashSet::new();
        loop {
            match updates.blocking_recv() {
                Ok(_) if self.is_stopped() => return,
                Ok(Update::General) => {}
                Ok(Update::Mission { id }) => {
                    self.relay(messenger, id);
                    continue;
                }
                Ok(Update::Everything | Update::Project { .. }) => continue,
                Err(RecvError::Lagged(_)) => {
                    let followed: Vec<_> = lock(&self.followed).keys().copied().collect();
                    followed
                        .into_iter()
                        .for_each(|id| self.relay(messenger, id));
                }
                Err(RecvError::Closed) => return,
            }
            let messages = {
                let Some(supervisor) = self.supervisor.upgrade() else {
                    return;
                };
                supervisor.new_messages(started, &mut seen)
            };
            let messages = match messages {
                Ok(messages) => messages,
                Err(error) => {
                    tracing::error!(%error, "can't read the general channel");
                    continue;
                }
            };
            for (author, text) in messages {
                if !matches!(*lock(&self.status), PluginStatus::ToLink { .. }) {
                    let message = Outgoing {
                        author: &author,
                        text: &text,
                        thread: None,
                    };
                    self.insist(|| messenger.send(&self.host, &message));
                }
                if self.is_stopped() {
                    return;
                }
            }
        }
    }

    /// Tries to send something until it works.
    fn insist(&self, send: impl Fn() -> Result<(), Problem>) {
        let mut pause = MIN_PAUSE;
        while !self.is_stopped() {
            match send() {
                Ok(()) => return,
                Err(error) => {
                    self.failed(&error);
                    self.pause(&mut pause);
                }
            }
        }
    }

    fn failed(&self, error: &Problem) {
        let plugin = &self.host.manifest.id;
        tracing::warn!(plugin, %error, "a plugin failed: trying again later");
        self.set_status(PluginStatus::Failed {
            error: error.0.clone(),
        });
    }

    fn set_status(&self, status: PluginStatus) {
        {
            let mut known = lock(&self.status);
            if self.is_stopped() || *known == status {
                return;
            }
            *known = status;
        }
        if let Some(supervisor) = self.supervisor.upgrade() {
            supervisor.publish(Update::Everything);
        }
    }

    /// Waits, for longer each time.
    fn pause(&self, pause: &mut Duration) {
        let mut left = *pause;
        while !left.is_zero() && !self.is_stopped() {
            thread::sleep(PAUSE_STEP);
            left = left.saturating_sub(PAUSE_STEP);
        }
        *pause = (*pause * 2).min(MAX_PAUSE);
    }
}

impl Supervisor {
    /// The messages of colleagues that are not in `seen`, with the name of their
    /// author, oldest first. They are added to it.
    fn new_messages(
        &self,
        since: SystemTime,
        seen: &mut HashSet<(SystemTime, Uuid)>,
    ) -> Result<Vec<(String, String)>, SupervisorError> {
        let messages = self.store().general(LAST_MESSAGES)?;
        let colleagues = self.store().colleagues()?;
        let mut new = Vec::new();
        for message in messages {
            let Some(id) = message.author else {
                continue;
            };
            if message.at < since || !seen.insert((message.at, id)) {
                continue;
            }
            if let Some(author) = colleagues.iter().find(|colleague| colleague.id() == id) {
                new.push((author.name().to_owned(), message.text));
            }
        }
        Ok(new)
    }
}

impl Supervisor {
    /// Lets a colleague write to the human out of the app, if there are plugins
    /// for that.
    pub(super) fn notify_skill(&self, colleague: Uuid) -> Option<Box<dyn Skill>> {
        let names: Vec<_> = self
            .plugins
            .all
            .iter()
            .filter(|plugin| plugin.messenger().is_some())
            .map(|plugin| plugin.manifest().name)
            .collect();
        if names.is_empty() {
            return None;
        }
        Some(Box::new(Notify {
            supervisor: self.itself.clone(),
            colleague,
            description: format!(
                "Sends a message to the human on their phone, through {}. Use it when they ask to \
                 be notified or told there, or if something can't wait for them to open the app. \
                 The input is the message, clear on its own. Simple Markdown is shown: bold, \
                 lists, links, but no tables. Charts and files are sent too, in the same blocks as in \
                 the app. Your name is added to it. If they reply there, you get it in your \
                 private conversation with them, and what you write in it is sent there too.",
                names.join(" or ")
            ),
        }))
    }

    /// Sends a message of a colleague with all the plugins that are ready.
    fn notify(&self, colleague: Uuid, text: &str) -> Result<String, BoxError> {
        let author = self.find_colleague(colleague)?;
        // Not locked while sending.
        let ready: Vec<_> = lock(&self.plugins.running)
            .values()
            .filter(|runner| runner.plugin.messenger().is_some())
            .filter(|runner| matches!(*lock(&runner.status), PluginStatus::On { .. }))
            .cloned()
            .collect();
        if ready.is_empty() {
            return Err(
                "nothing is linked, or it does not work for now: the human can see to it \
                        in the administration of the app, among the connectors"
                    .into(),
            );
        }
        let thread = thread(colleague, Some(text));
        let message = Outgoing {
            author: author.name(),
            text,
            thread: Some(&thread),
        };
        let mut sent = Vec::new();
        let mut last_error = None;
        for runner in &ready {
            let Some(messenger) = runner.plugin.messenger() else {
                continue;
            };
            match messenger.send(&runner.host, &message) {
                Ok(()) => sent.push(runner.host.manifest.name.clone()),
                Err(error) => last_error = Some(error),
            }
        }
        match last_error {
            Some(error) if sent.is_empty() => Err(error.to_string().into()),
            _ => Ok(format!("sent through {}", sent.join(" and "))),
        }
    }
}

impl Supervisor {
    /// The tools of all plugins. Colleagues only see those that are set up.
    pub(super) fn plugin_skills(&self) -> Vec<Box<dyn Skill>> {
        let mut skills: Vec<Box<dyn Skill>> = Vec::new();
        for plugin in &self.plugins.all {
            let id = plugin.manifest().id;
            for tool in plugin.tools() {
                skills.push(Box::new(PluginSkill {
                    supervisor: self.itself.clone(),
                    plugin: id.clone(),
                    tool,
                }));
            }
        }
        skills
    }
}

/// Looks for a signal of a plugin.
pub(super) struct PluginWatch {
    runner: Arc<Runner>,
    signal: Signal,
}

impl PluginWatch {
    pub(super) fn info(&self) -> SignalInfo {
        SignalInfo {
            name: self.signal.name.clone(),
            description: self.signal.description.clone(),
        }
    }

    /// Finds what happened since this position.
    pub(super) fn find(&self, since: Option<&str>) -> Result<engine::News, BoxError> {
        let Runner { plugin, host, .. } = &*self.runner;
        let news = plugin.look(host, &self.signal.name, since);
        let news = news.map_err(|error| error.to_string())?;
        Ok(engine::News {
            position: news.position,
            text: news.text,
        })
    }

    /// Where it stopped last time.
    pub(super) fn position(&self) -> Result<Option<String>, BoxError> {
        let position = self.runner.host.load(&self.key());
        Ok(position.map_err(|error| error.to_string())?)
    }

    /// Fails if the plugin was stopped in the meantime.
    pub(super) fn remember(&self, position: &str) -> Result<(), BoxError> {
        let saved = self.runner.host.save(&self.key(), position);
        Ok(saved.map_err(|error| error.to_string())?)
    }

    fn key(&self) -> String {
        format!("signal-{}", self.signal.name)
    }
}

/// A tool of a plugin.
struct PluginSkill {
    supervisor: Weak<Supervisor>,
    plugin: String,
    tool: Tool,
}

impl PluginSkill {
    /// The plugin, if it is set up.
    fn runner(&self) -> Result<Arc<Runner>, BoxError> {
        let supervisor = self.supervisor.upgrade().ok_or("the program is stopping")?;
        let runner = lock(&supervisor.plugins.running).get(&self.plugin).cloned();
        runner.ok_or_else(|| "this is not set up anymore".into())
    }
}

impl Skill for PluginSkill {
    fn name(&self) -> &str {
        &self.tool.name
    }

    fn is_available(&self) -> bool {
        self.runner().is_ok()
    }

    fn description(&self) -> &str {
        &self.tool.description
    }

    fn requires_approval(&self) -> bool {
        self.tool.requires_approval
    }

    fn check(&self, input: &str) -> Result<(), BoxError> {
        let runner = self.runner()?;
        let checked = runner.plugin.check(&self.tool.name, input);
        checked.map_err(|error| error.to_string().into())
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        let runner = self.runner()?;
        let done = runner.plugin.run(&runner.host, &self.tool.name, input);
        done.map_err(|error| error.to_string().into())
    }
}

/// Needs no approval: only the human gets it.
struct Notify {
    supervisor: Weak<Supervisor>,
    colleague: Uuid,
    description: String,
}

impl Skill for Notify {
    fn name(&self) -> &str {
        "notify_human"
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        let text = input.trim();
        engine::check_message(text)?;
        let supervisor = self.supervisor.upgrade().ok_or("the program is stopping")?;
        supervisor.notify(self.colleague, text)
    }
}

/// What a plugin can reach.
struct PluginHost {
    supervisor: Weak<Supervisor>,
    store: Arc<Mutex<Store>>,
    network: Network,
    manifest: Manifest,
    settings: Settings,
    keeps: bool,
    is_stopped: Arc<AtomicBool>,
}

impl Host for PluginHost {
    fn post(&self, url: &str, body: &Value) -> Result<Answer, Problem> {
        self.network
            .ask(&self.manifest, &self.settings, url, Some(Body::Json(body)))
    }

    fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.supervisor.upgrade()?.file(path).ok()
    }

    fn upload(
        &self,
        url: &str,
        fields: &[(&str, &str)],
        file: &File<'_>,
    ) -> Result<Answer, Problem> {
        let body = Body::Form(fields, file);
        self.network
            .ask(&self.manifest, &self.settings, url, Some(body))
    }

    fn get(&self, url: &str) -> Result<Answer, Problem> {
        self.network.ask(&self.manifest, &self.settings, url, None)
    }

    fn account(&self) -> Result<String, Problem> {
        Network::account(&self.manifest, &self.settings)
    }

    fn load(&self, key: &str) -> Result<Option<String>, Problem> {
        if !self.keeps {
            return Ok(None);
        }
        Ok(lock(&self.store).plugin_state(&self.manifest.id, key)?)
    }

    fn save(&self, key: &str, value: &str) -> Result<(), Problem> {
        let mut store = lock(&self.store);
        if !self.keeps || self.is_stopped.load(Ordering::Acquire) {
            let text = Text::untranslated("this connector is stopped");
            return Err(Problem(text.with("fr", "ce connecteur est arrêté")));
        }
        Ok(store.save_plugin_state(&self.manifest.id, key, value)?)
    }
}
