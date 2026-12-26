//! Runs plugins: what the human writes with them goes to the general channel, and
//! what colleagues write there goes to them.
//!
//! A colleague can also notify the human in private. A reply goes to the conversation
//! with this colleague, whose answers are then sent back too, until the human writes
//! from the app. The same goes for those who got what the human wrote in the general
//! channel with a plugin: they may answer in private.
//!
//! What needs an approval is asked there too, whoever asks. The first reply counts, from
//! there or from the app.
//!
//! Other plugins give tools to colleagues, who only see them once they are set up.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use ::plugins::{
    Answer, Approval, Body, File, Host, Incoming, MailRequest, MailTrouble, Manifest, Messenger,
    Network, Outcome, Outgoing, Plugin, Problem, Reply, Request, Signal, Tool,
};
use engine::{BoxError, Channel, Event, MissionStatus, Report, SignalInfo, Skill, State};
use protocol::{
    AccountDetails, AccountTool, NewAccount, PluginSetting, PluginStatus, SettingKind, Text,
    ToolAccess, Update,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use skills::mail::{Account as MailAccount, Mail, Trouble};
use store::{Account, Store};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use uuid::Uuid;

use super::{Action, ColleagueView, Supervisor, SupervisorError, lock, missions};

const MIN_PAUSE: Duration = Duration::from_secs(5);
const MAX_PAUSE: Duration = Duration::from_secs(60);
/// The same, for what does not carry messages: servers may block those who insist with a
/// wrong password.
const MAX_CHECK_PAUSE: Duration = Duration::from_secs(15 * 60);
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
/// Starts what tells the tools and signals of an account from those of the others.
const SEPARATOR: &str = "__";
/// How many characters of the name of an account are kept in its id: models refuse long
/// names of tools.
const MAX_SLUG: usize = 20;

/// Told to the human who wrote from a plugin.
fn unheard() -> Text {
    Text::untranslated("Message not delivered: no matching colleague is active.").with(
        "fr",
        "Message non distribué : aucun collègue concerné n'est actif.",
    )
}

/// Told to those who wrote to a single colleague.
fn on_leave(name: &str) -> Text {
    Text::untranslated(format!(
        "{name} is on leave, and will read your message once back."
    ))
    .with(
        "fr",
        format!("{name} est en congé et lira votre message à son retour."),
    )
}

/// Told to them too.
fn refused() -> Text {
    Text::untranslated("Message not delivered: it may be too long.")
        .with("fr", "Message non distribué : il est peut-être trop long.")
}

/// Where the tools chosen by the human are kept.
const CHOICE: &str = "tool-access";
/// Where the approvals that were asked and have no reply yet are kept.
const ASKED: &str = "asked";
/// How many characters of the objective of a mission name it.
const MAX_OBJECTIVE: usize = 50;
/// How long names of tools can be for models.
const MAX_TOOL_NAME: usize = 64;
/// How many characters of the description of a tool are shown to the human.
const MAX_SUMMARY: usize = 200;

type Choice = BTreeMap<String, ToolAccess>;
type Settings = BTreeMap<String, String>;

/// The plugins of the server.
pub(super) struct Plugins {
    all: Vec<Arc<dyn Plugin>>,
    network: Network,
    /// The accounts whose settings are filled in, by id.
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
        for runner in sorted(&running) {
            let signals = runner.plugin.signals().into_iter();
            watches.extend(signals.map(|signal| PluginWatch {
                info: SignalInfo {
                    name: runner.host.named(&signal.name),
                    description: runner.about(&signal.description),
                },
                runner: Arc::clone(runner),
                signal,
            }));
        }
        watches
    }

    /// No account is for this colleague anymore, if it is for some only.
    pub(super) fn forget_colleague(&self, colleague: Uuid) {
        for runner in lock(&self.running).values() {
            if let Some(access) = &mut lock(&runner.details).access {
                access.retain(|id| *id != colleague);
            }
        }
    }

    /// Describes all plugins, with their accounts.
    pub(super) fn describe(&self, accounts: &[Account]) -> Vec<protocol::Plugin> {
        // Not locked while the store is read.
        let running = lock(&self.running).clone();
        let describe_account = |account: &Account| protocol::Account {
            id: account.id.clone(),
            name: account.name.clone(),
            colleagues: account.access.clone(),
            status: match running.get(&account.id) {
                Some(runner) => lock(&runner.status).clone(),
                None => PluginStatus::Off,
            },
            tools: running
                .get(&account.id)
                .map_or_else(Vec::new, |runner| runner.choice()),
        };
        let describe = |plugin: &Arc<dyn Plugin>| {
            let manifest = plugin.manifest();
            let own = accounts.iter().filter(|a| a.plugin == manifest.id);
            let accounts: Vec<_> = own.map(describe_account).collect();
            let first = accounts.first();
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
                        is_optional: setting.is_optional,
                    })
                    .collect(),
                status: first.map_or(PluginStatus::Off, |account| account.status.clone()),
                accounts,
                has_many: has_many(&**plugin),
                has_choice: manifest.has_choice,
            }
        };
        self.all.iter().map(describe).collect()
    }
}

/// Always in the same order.
fn sorted(running: &HashMap<String, Arc<Runner>>) -> Vec<&Arc<Runner>> {
    let mut runners: Vec<_> = running.values().collect();
    runners.sort_by(|a, b| a.host.account.cmp(&b.host.account));
    runners
}

/// Messengers are for the human, not for some colleagues.
fn has_many(plugin: &dyn Plugin) -> bool {
    plugin.messenger().is_none()
}

/// An id for a new account of a plugin, readable by models.
fn new_id(plugin: &str, name: &str, accounts: &[Account]) -> String {
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        let c = match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_ascii_alphanumeric() => c,
            _ => '_',
        };
        if slug.len() < MAX_SLUG && !(c == '_' && (slug.is_empty() || slug.ends_with('_'))) {
            slug.push(c);
        }
    }
    let slug = slug.trim_end_matches('_');
    let slug = if slug.is_empty() { "account" } else { slug };
    let id = format!("{plugin}{SEPARATOR}{slug}");
    let is_free = |id: &String| accounts.iter().all(|account| account.id != *id);
    let others = (2..).map(|number| format!("{id}{number}"));
    let mut ids = std::iter::once(id.clone()).chain(others);
    ids.find(is_free).unwrap_or(id)
}

/// Checks that the name of an account tells it from the other ones of its plugin.
fn check_name(account: &Account, accounts: &[Account]) -> Result<(), SupervisorError> {
    if account.name.chars().count() > protocol::MAX_ACCOUNT_NAME {
        return Err(SupervisorError::InvalidAccount("the name is too long"));
    }
    let name = account.name.to_lowercase();
    let is_taken = accounts.iter().any(|other| {
        other.plugin == account.plugin
            && other.id != account.id
            && other.name.to_lowercase() == name
    });
    match is_taken {
        true => Err(SupervisorError::InvalidAccount("the name is taken")),
        false => Ok(()),
    }
}

impl Supervisor {
    /// Finds an account, or the first one that a plugin would have.
    fn account(&self, id: &str) -> Result<(&Arc<dyn Plugin>, Account), SupervisorError> {
        let known = self.store().accounts()?.into_iter().find(|a| a.id == id);
        let account = known.unwrap_or_else(|| Account {
            id: id.into(),
            plugin: id.into(),
            name: String::new(),
            access: None,
        });
        let plugin = self.plugins.find(&account.plugin);
        let plugin = plugin.map_err(|_| SupervisorError::UnknownPlugin(id.into()))?;
        Ok((plugin, account))
    }

    /// Starts the plugins whose settings are filled in.
    pub(super) fn start_plugins(&self) -> Result<(), SupervisorError> {
        let accounts = self.store().accounts()?;
        for account in accounts {
            // Another version may have had other plugins.
            let Ok(plugin) = self.plugins.find(&account.plugin) else {
                continue;
            };
            let settings = self.store().account_settings(&account.id)?;
            // A new version may need something more.
            if check(&plugin.manifest(), &settings).is_ok() {
                self.run_plugin(plugin, account, settings);
            }
        }
        Ok(())
    }

    /// Fills in the settings of an account, or those of the first one of a plugin, and
    /// starts it. If it already ran, it starts again from nothing.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownPlugin`], [`SupervisorError::InvalidSettings`] or
    /// [`SupervisorError::Store`].
    pub fn set_up_plugin(&self, id: &str, values: Settings) -> Result<(), SupervisorError> {
        // One change at a time.
        let _changing = lock(&self.assigning);
        let (plugin, account) = self.account(id)?;
        if plugin.manifest().has_choice && account.id == account.plugin {
            return Err(SupervisorError::InvalidAccount("it needs a name"));
        }
        self.save_account(plugin, account, values)
    }

    /// Adds an account to a plugin and starts it. All colleagues can use it.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::InvalidAccount`], or the same as
    /// [`set_up_plugin`](Self::set_up_plugin).
    pub fn add_account(&self, plugin: &str, new: NewAccount) -> Result<(), SupervisorError> {
        let plugin = self.plugins.find(plugin)?;
        let name = new.name.trim();
        if name.is_empty() {
            return Err(SupervisorError::InvalidAccount("the name is blank"));
        }
        if !has_many(&**plugin) {
            return Err(SupervisorError::InvalidAccount("there can be only one"));
        }
        let _changing = lock(&self.assigning);
        let accounts = self.store().accounts()?;
        let id = plugin.manifest().id;
        let account = Account {
            id: new_id(&id, name, &accounts),
            plugin: id,
            name: name.into(),
            access: None,
        };
        self.save_account(plugin, account, new.values)
    }

    fn save_account(
        &self,
        plugin: &Arc<dyn Plugin>,
        account: Account,
        values: Settings,
    ) -> Result<(), SupervisorError> {
        let values = trimmed(values);
        check(&plugin.manifest(), &values)?;
        check_name(&account, &self.store().accounts()?)?;
        self.stop_plugin(&account.id);
        self.store().save_account(&account, Some(&values))?;
        self.run_plugin(plugin, account, values);
        self.publish(Update::Everything);
        Ok(())
    }

    /// Renames an account, and chooses who can use it. This takes effect at once.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownPlugin`] if it is not set up,
    /// [`SupervisorError::UnknownColleague`], [`SupervisorError::InvalidAccount`] or
    /// [`SupervisorError::Store`].
    pub fn change_account(&self, id: &str, new: AccountDetails) -> Result<(), SupervisorError> {
        let _changing = lock(&self.assigning);
        let accounts = self.store().accounts()?;
        let known = accounts.iter().find(|account| account.id == id);
        let known = known.ok_or_else(|| SupervisorError::UnknownPlugin(id.into()))?;
        if !has_many(&**self.plugins.find(&known.plugin)?) {
            return Err(SupervisorError::InvalidAccount("there can be only one"));
        }
        for colleague in new.colleagues.iter().flatten() {
            self.find_colleague(*colleague)?;
        }
        let account = Account {
            name: new.name.trim().into(),
            access: new.colleagues,
            ..known.clone()
        };
        check_name(&account, &accounts)?;
        self.store().save_account(&account, None)?;
        if let Some(runner) = lock(&self.plugins.running).get(id) {
            *lock(&runner.details) = account;
        }
        self.publish(Update::Everything);
        Ok(())
    }

    /// Chooses the tools of an account that colleagues can use, and how. This takes effect
    /// at once.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownPlugin`] if it is not set up,
    /// [`SupervisorError::InvalidSettings`] if one of them does not exist or if there is
    /// nothing to choose, or [`SupervisorError::Store`].
    pub fn choose_tools(&self, id: &str, new: &Choice) -> Result<(), SupervisorError> {
        let _changing = lock(&self.assigning);
        let runner = lock(&self.plugins.running).get(id).cloned();
        let runner = runner.ok_or_else(|| SupervisorError::UnknownPlugin(id.into()))?;
        let known = runner.choice();
        for name in new.keys() {
            if known.iter().all(|tool| tool.name != *name) {
                return Err(SupervisorError::InvalidSettings(format!("unknown: {name}")));
            }
        }
        let text = serde_json::to_string(new).expect("names are texts");
        self.store().save_plugin_state(id, CHOICE, &text)?;
        self.publish(Update::Everything);
        Ok(())
    }

    /// Stops an account, or the first one of a plugin, and forgets its settings. Does
    /// nothing if it has none.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownPlugin`] or [`SupervisorError::Store`].
    pub fn remove_plugin(&self, id: &str) -> Result<(), SupervisorError> {
        // One change at a time.
        let _changing = lock(&self.assigning);
        self.account(id)?;
        self.stop_plugin(id);
        self.store().delete_account(id)?;
        self.publish(Update::Everything);
        Ok(())
    }

    /// Checks that a plugin, or one of its accounts, works, and tells what it did: with these settings
    /// without keeping them, or with its own ones if there are none.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Plugin`] with the reason if it does not, or the same as
    /// [`set_up_plugin`](Self::set_up_plugin).
    pub fn test_plugin(&self, id: &str, values: Settings) -> Result<Text, SupervisorError> {
        let (plugin, account) = self.account(id)?;
        let manifest = plugin.manifest();
        let has_choice = manifest.has_choice;
        let is_trial = !values.is_empty();
        let values = trimmed(values);
        let settings = if is_trial {
            values
        } else {
            self.store().account_settings(id)?
        };
        check(&manifest, &settings)?;
        let host = PluginHost {
            supervisor: self.itself.clone(),
            store: Arc::clone(&self.store),
            network: self.plugins.network.clone(),
            manifest,
            account: account.id,
            settings,
            // What was kept is about other settings.
            keeps: !is_trial,
            is_stopped: Arc::default(),
        };
        let tested = plugin.test(&host).map_err(SupervisorError::Plugin)?;
        if has_choice && !is_trial {
            // Its tools may have changed.
            self.publish(Update::Everything);
        }
        Ok(tested)
    }

    fn stop_plugin(&self, id: &str) {
        if let Some(runner) = lock(&self.plugins.running).remove(id) {
            // Locked so that nothing is saved after this.
            let _store = self.store();
            runner.is_stopped.store(true, Ordering::Release);
        }
    }

    fn run_plugin(&self, plugin: &Arc<dyn Plugin>, account: Account, settings: Settings) {
        // Already stopping.
        let Some(updates) = self.subscribe() else {
            return;
        };
        let id = account.id.clone();
        let is_stopped = Arc::new(AtomicBool::new(false));
        let runner = Arc::new(Runner {
            supervisor: self.itself.clone(),
            plugin: Arc::clone(plugin),
            details: Mutex::new(account),
            status: Mutex::new(PluginStatus::Starting),
            followed: Mutex::default(),
            is_stopped: Arc::clone(&is_stopped),
            host: PluginHost {
                supervisor: self.itself.clone(),
                store: Arc::clone(&self.store),
                network: self.plugins.network.clone(),
                manifest: plugin.manifest(),
                account: id.clone(),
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

/// Leaves out what is blank.
fn trimmed(values: Settings) -> Settings {
    let trim = |(key, value): (String, String)| (key, value.trim().to_owned());
    let values = values.into_iter().map(trim);
    values.filter(|(_, value)| !value.is_empty()).collect()
}

/// Checks that nothing is missing, nor unknown.
fn check(manifest: &Manifest, settings: &Settings) -> Result<(), SupervisorError> {
    let is_known = |key: &String| manifest.settings.iter().any(|setting| setting.key == *key);
    if let Some(key) = settings.keys().find(|key| !is_known(key)) {
        return Err(SupervisorError::InvalidSettings(format!("unknown: {key}")));
    }
    for setting in &manifest.settings {
        if !setting.is_optional && !settings.contains_key(&setting.key) {
            let missing = format!("missing: {}", setting.key);
            return Err(SupervisorError::InvalidSettings(missing));
        }
    }
    Ok(())
}

/// An account of a plugin at work. A messenger has three threads: one waits for messages, another
/// sends them, and the last one shows that some are coming.
struct Runner {
    supervisor: Weak<Supervisor>,
    plugin: Arc<dyn Plugin>,
    host: PluginHost,
    /// Its name and who can use it may change.
    details: Mutex<Account>,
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

/// An approval that was asked with a plugin.
#[derive(Serialize, Deserialize)]
struct Asked {
    /// Position of the request in the journal of the mission.
    request: usize,
    /// Identifies the message for the plugin.
    message: String,
}

/// Those without a reply yet, by mission.
type AllAsked = BTreeMap<Uuid, Asked>;

/// An approval that a mission waits for.
struct Pending {
    request: usize,
    colleague: Uuid,
    author: String,
    skill: String,
    account: Option<String>,
    /// The mission that it would change, in a few words.
    mission: Option<String>,
    text: String,
}

/// Identifies a request among those of all missions.
fn approval_id(mission: Uuid, request: usize) -> String {
    format!("{}-{request}", mission.simple())
}

fn read_approval_id(id: &str) -> Option<(Uuid, usize)> {
    let (mission, request) = id.split_once('-')?;
    Some((mission.parse().ok()?, request.parse().ok()?))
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
    fn is_for(&self, colleague: Option<Uuid>) -> bool {
        match &lock(&self.details).access {
            Some(access) => colleague.is_some_and(|id| access.contains(&id)),
            None => true,
        }
    }

    /// Its tools with the names that colleagues see, and how they can use them.
    fn tools(&self) -> Vec<(Tool, String, ToolAccess)> {
        let has_choice = self.host.manifest.has_choice;
        // Without the choice of the human, none can be used.
        let choice: Choice = match has_choice {
            true => {
                let kept = self.host.load(CHOICE).ok().flatten();
                kept.and_then(|kept| serde_json::from_str(&kept).ok())
                    .unwrap_or_default()
            }
            false => Choice::new(),
        };
        let mut names = HashSet::new();
        let mut tools = Vec::new();
        for tool in self.plugin.tools(&self.host) {
            let access = match (has_choice, tool.requires_approval) {
                (true, _) => choice.get(&tool.name).copied().unwrap_or_default(),
                (false, true) => ToolAccess::Ask,
                (false, false) => ToolAccess::Always,
            };
            // Those of a service may only differ by what models don't accept.
            let others = (2..).map(|number| format!("{number}_{}", tool.name));
            let mut candidates = std::iter::once(tool.name.clone())
                .chain(others)
                .map(|name| self.host.named(&name));
            let name = candidates.find(|name| !names.contains(name));
            let name = name.unwrap_or_default();
            names.insert(name.clone());
            tools.push((tool, name, access));
        }
        tools
    }

    /// The tools that the human can choose.
    fn choice(&self) -> Vec<AccountTool> {
        if !self.host.manifest.has_choice {
            return Vec::new();
        }
        let summary = |text: &str| {
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            match text.char_indices().nth(MAX_SUMMARY) {
                Some((end, _)) => format!("{}…", &text[..end]),
                None => text,
            }
        };
        let tools = self.tools().into_iter();
        tools
            .map(|(tool, _, access)| AccountTool {
                description: summary(&tool.description),
                name: tool.name,
                access,
            })
            .collect()
    }

    /// Completes the description of a tool or signal with the name of the account.
    fn about(&self, description: &str) -> String {
        match lock(&self.details).name.as_str() {
            "" => description.into(),
            name => format!("{description} This one is for the account {name:?}."),
        }
    }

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
                    self.pause(&mut pause, MAX_CHECK_PAUSE);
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
                    self.pause(&mut pause, MAX_PAUSE);
                }
            }
        }
    }

    fn receive_once(&self, messenger: &dyn Messenger) -> Result<(), Problem> {
        self.set_status(messenger.status(&self.host)?);
        for incoming in messenger.receive(&self.host)? {
            let Some(supervisor) = self.supervisor.upgrade() else {
                return Ok(());
            };
            if self.is_stopped() {
                return Ok(());
            }
            // Before looking for who can read it.
            supervisor.call_everyone_back();
            let (text, thread) = match incoming {
                Incoming::Message { text, thread } => (text, thread),
                Incoming::Approved { id } => {
                    self.decide(supervisor, &id, |request| Action::Approve { request })?;
                    continue;
                }
                Incoming::Denied { id, reason } => {
                    self.decide(supervisor, &id, |request| Action::Deny { request, reason })?;
                    continue;
                }
            };
            let heard = match &thread {
                Some(thread) => self.hear_in_private(&supervisor, thread, &text),
                None => {
                    let is_heard = self.hear_in_general(&supervisor, &text);
                    is_heard.map(|is_heard| (!is_heard).then(unheard))
                }
            };
            let problem = match heard {
                Ok(None) => continue,
                Ok(Some(problem)) => problem,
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

    /// Replies to a request for approval, if it still waits for that, and follows what
    /// comes out of it. What became of the request is shown by [`review`](Self::review).
    fn decide(
        &self,
        supervisor: Arc<Supervisor>,
        id: &str,
        action: impl FnOnce(usize) -> Action,
    ) -> Result<(), SupervisorError> {
        let Some((mission, request)) = read_approval_id(id) else {
            return Ok(());
        };
        let view = match supervisor.mission(mission) {
            Ok(view) => view,
            Err(SupervisorError::UnknownMission(_)) => return Ok(()),
            Err(error) => return Err(error),
        };
        if view.pending_request() != Some(request) {
            return Ok(());
        }
        if let Some(colleague) = view.overview.mission.colleague_id() {
            let colleague = supervisor.colleague(colleague)?;
            // Before replying: the outcome may come at once.
            self.followed(&colleague, |followed| {
                if colleague.conversation.overview.mission.id() == mission {
                    followed.is_unanswered = true;
                } else {
                    followed.asked.insert(mission);
                }
            });
        }
        let action = action(request);
        // What is approved is done at once, which may be long: others must be heard.
        thread::spawn(move || {
            if let Err(error) = supervisor.act(mission, action) {
                tracing::info!(%mission, %error, "a reply to a request came too late");
            }
        });
        Ok(())
    }

    /// Asks for the approval that a mission waits for, and shows what became of the one
    /// that it waited for before.
    fn review(&self, messenger: &dyn Messenger, mission: Uuid, asked: &mut AllAsked) {
        // Not kept while sending.
        let state = self.supervisor.upgrade().map(|supervisor| {
            let pending = supervisor.pending_approval(mission)?;
            let known = asked.get(&mission).map(|known| known.request);
            let outcome = match known {
                Some(known) if pending.as_ref().map(|it| it.request) != Some(known) => {
                    Some(supervisor.outcome(mission, known)?)
                }
                _ => None,
            };
            Ok::<_, SupervisorError>((pending, outcome))
        });
        let (pending, outcome) = match state {
            Some(Ok(state)) => state,
            Some(Err(error)) => {
                tracing::error!(%mission, %error, "can't read what a mission waits for");
                return;
            }
            None => return,
        };
        if let Some(outcome) = outcome
            && let Some(known) = asked.remove(&mission)
        {
            self.insist(|| messenger.settle(&self.host, &known.message, outcome));
            self.keep(asked);
        }
        // Commands are only run by the app in which they are approved.
        let is_here = |skill: &str| skill != protocol::RUN_ON_COMPUTER;
        let pending = pending.filter(|it| is_here(&it.skill));
        let Some(pending) = pending.filter(|_| !asked.contains_key(&mission)) else {
            return;
        };
        // Otherwise, this is looked at again once it works.
        if !matches!(*lock(&self.status), PluginStatus::On { .. }) {
            return;
        }
        let approval = Approval {
            id: &approval_id(mission, pending.request),
            author: &pending.author,
            skill: &pending.skill,
            account: pending.account.as_deref(),
            mission: pending.mission.as_deref(),
            text: &pending.text,
            thread: &thread(pending.colleague, None),
        };
        if let Some(message) = self.insist(|| messenger.ask(&self.host, &approval)) {
            let request = pending.request;
            asked.insert(mission, Asked { request, message });
            self.keep(asked);
        }
    }

    /// Same as [`review`](Self::review), for all missions.
    fn review_all(&self, messenger: &dyn Messenger, asked: &mut AllAsked) {
        let waiting = self.supervisor.upgrade().map(|it| it.store().missions());
        let mut missions: Vec<_> = asked.keys().copied().collect();
        match waiting {
            Some(Ok(all)) => {
                let waiting = all.iter().filter(|it| it.pending_request.is_some());
                missions.extend(waiting.map(|it| it.mission.id()));
            }
            Some(Err(error)) => tracing::error!(%error, "can't read what missions wait for"),
            None => return,
        }
        for mission in missions {
            self.review(messenger, mission, asked);
        }
    }

    /// Remembers what was asked, not to do it again after a restart.
    fn keep(&self, asked: &AllAsked) {
        let kept = serde_json::to_string(asked).map_err(Problem::from);
        if let Err(error) = kept.and_then(|kept| self.host.save(ASKED, &kept)) {
            tracing::warn!(%error, "can't remember which approvals were asked");
        }
    }

    /// Follows a conversation, where the human is about to write this.
    fn follow(&self, view: &ColleagueView, written: &str) {
        self.followed(view, |followed| {
            followed.written.push_back(written.to_owned());
        });
    }

    /// Follows a conversation from now on, if it is not yet, and changes what is known.
    fn followed(&self, view: &ColleagueView, change: impl FnOnce(&mut Followed)) {
        let overview = &view.conversation.overview;
        let mut followed = lock(&self.followed);
        let followed = followed
            .entry(overview.mission.id())
            .or_insert_with(|| Followed {
                colleague: view.colleague.id(),
                author: view.colleague.name().to_owned(),
                seen: overview.journal_len,
                written: VecDeque::new(),
                asked: HashSet::new(),
                is_unanswered: false,
            });
        change(followed);
    }

    /// Writes to a colleague in private, and follows the conversation from there.
    /// Returns why it is not read now, if so.
    fn hear_in_private(
        &self,
        supervisor: &Supervisor,
        thread: &str,
        text: &str,
    ) -> Result<Option<Text>, SupervisorError> {
        let Some((colleague, text)) = reply(thread, text) else {
            return Ok(Some(unheard()));
        };
        engine::check_message(&text)?;
        let view = match supervisor.colleague(colleague) {
            Ok(view) => view,
            Err(SupervisorError::UnknownColleague(_)) => return Ok(Some(unheard())),
            Err(error) => return Err(error),
        };
        let overview = &view.conversation.overview;
        if overview.mission.status() != MissionStatus::Active || !view.conversation.running {
            return Ok(Some(unheard()));
        }

        // Before writing: the answer may come at once.
        let id = overview.mission.id();
        self.follow(&view, &text);
        let say = Action::Say {
            text,
            channel: Channel::Private,
        };
        match supervisor.act(id, say) {
            Ok(said) => Ok(said.away.then(|| on_leave(view.colleague.name()))),
            Err(error) => {
                lock(&self.followed).remove(&id);
                match error {
                    SupervisorError::AgentStopped | SupervisorError::MissionOver(_) => {
                        Ok(Some(unheard()))
                    }
                    error => Err(error),
                }
            }
        }
    }

    /// Sends what is new in a conversation, if it is followed.
    fn relay(&self, messenger: &dyn Messenger, conversation: Uuid) {
        while let Some((colleague, author, news)) = self.news(conversation) {
            let thread = thread(colleague, None);
            for text in news {
                let message = Outgoing {
                    author: &author,
                    text: &text,
                    thread: Some(&thread),
                };
                self.insist(|| messenger.send(&self.host, &message));
            }
        }
    }

    /// The colleague of a conversation, its name, and what is new there. `None` once
    /// there is nothing more.
    fn news(&self, conversation: Uuid) -> Option<(Uuid, String, Vec<String>)> {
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
                | Event::HumanAsked { question: text } => news.push(text),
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
                        // Approvals are asked apart.
                        Report::NeedsApproval { .. }
                        | Report::OutOfBudget { .. }
                        | Report::Sprint { .. } => continue,
                    };
                    known.asked.remove(&mission);
                    news.push(answer);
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
                .is_ok_and(|view| view.running && !view.away && view.overview.state == State::Ready)
        })
    }

    /// Sends what colleagues write from now on.
    fn send(&self, messenger: &dyn Messenger, mut updates: Receiver<Update>, started: SystemTime) {
        // By time and author: a message may be older than one already sent, if its
        // author was slower.
        let mut seen = HashSet::new();
        let kept = self.host.load(ASKED).ok().flatten();
        let mut asked: AllAsked = kept
            .and_then(|kept| serde_json::from_str(&kept).ok())
            .unwrap_or_default();
        loop {
            match updates.blocking_recv() {
                Ok(_) if self.is_stopped() => return,
                Ok(Update::General) => {}
                Ok(Update::Mission { id }) => {
                    self.relay(messenger, id);
                    self.review(messenger, id, &mut asked);
                    continue;
                }
                // Among others, the plugin may work again.
                Ok(Update::Everything) => {
                    self.review_all(messenger, &mut asked);
                    continue;
                }
                Ok(Update::Project { .. }) => continue,
                Err(RecvError::Lagged(_)) => {
                    let followed: Vec<_> = lock(&self.followed).keys().copied().collect();
                    followed
                        .into_iter()
                        .for_each(|id| self.relay(messenger, id));
                    self.review_all(messenger, &mut asked);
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

    /// Tries to send something until it works. `None` if the plugin was stopped before.
    fn insist<T>(&self, send: impl Fn() -> Result<T, Problem>) -> Option<T> {
        let mut pause = MIN_PAUSE;
        while !self.is_stopped() {
            match send() {
                Ok(sent) => return Some(sent),
                Err(error) => {
                    self.failed(&error);
                    self.pause(&mut pause, MAX_PAUSE);
                }
            }
        }
        None
    }

    fn failed(&self, error: &Problem) {
        let plugin = &self.host.account;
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
    fn pause(&self, pause: &mut Duration, max: Duration) {
        let mut left = *pause;
        while !left.is_zero() && !self.is_stopped() {
            thread::sleep(PAUSE_STEP);
            left = left.saturating_sub(PAUSE_STEP);
        }
        *pause = (*pause * 2).min(max);
    }
}

impl Supervisor {
    /// The approval that a mission waits for, if it does.
    fn pending_approval(&self, mission: Uuid) -> Result<Option<Pending>, SupervisorError> {
        let Some(overview) = self.store().mission(mission)? else {
            return Ok(None);
        };
        let (State::AwaitingApproval { skill, input }, Some(request), Some(colleague)) = (
            overview.state,
            overview.pending_request,
            overview.mission.colleague_id(),
        ) else {
            return Ok(None);
        };
        let author = self.find_colleague(colleague)?.name().to_owned();
        let (id, rest) = input.trim().split_once('\n').unwrap_or((input.trim(), ""));
        let changed = match (missions::changes(&skill), id.trim().parse()) {
            (true, Ok(id)) => self.store().mission(id)?,
            _ => None,
        };
        let changed = changed.map(|overview| overview.mission.objective().to_owned());
        // As in the app.
        let text = match &changed {
            Some(_) if skill == "change_mission" => rest.trim().to_owned(),
            Some(objective) => objective.clone(),
            // Read there as the tool will.
            None => input,
        };
        let (skill, account) = match skill.rsplit_once(SEPARATOR) {
            Some((skill, account)) => (skill.to_owned(), Some(account.replace('_', " "))),
            None => (skill, None),
        };
        Ok(Some(Pending {
            request,
            colleague,
            author,
            skill,
            account,
            mission: changed.map(|objective| {
                let line = objective.lines().next().unwrap_or_default();
                match line.char_indices().nth(MAX_OBJECTIVE) {
                    Some((end, _)) => format!("{}…", line[..end].trim_end()),
                    None => line.to_owned(),
                }
            }),
            text,
        }))
    }

    /// What became of a request for approval that a mission does not wait for anymore.
    fn outcome(&self, mission: Uuid, request: usize) -> Result<Outcome, SupervisorError> {
        // Notes may be written before the reply.
        let entries = self.store().journal(mission, request + 1, PAGE)?;
        let outcome = entries.iter().find_map(|entry| match entry.event {
            Event::ApprovalGranted { .. } => Some(Outcome::Approved),
            Event::ApprovalDenied { .. } => Some(Outcome::Denied),
            Event::ApprovalRequested { .. } => Some(Outcome::Outdated),
            _ => None,
        });
        Ok(outcome.unwrap_or(Outcome::Outdated))
    }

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

    /// The plugins that can write to the human now.
    fn ready_messengers(&self) -> Vec<Arc<Runner>> {
        lock(&self.plugins.running)
            .values()
            .filter(|runner| runner.plugin.messenger().is_some())
            .filter(|runner| matches!(*lock(&runner.status), PluginStatus::On { .. }))
            .cloned()
            .collect()
    }

    /// Tells something to the human, in the name of nobody, with all the plugins that are
    /// ready.
    pub(super) fn tell(&self, text: &Text) {
        // Not locked while sending.
        for runner in self.ready_messengers() {
            let Some(messenger) = runner.plugin.messenger() else {
                continue;
            };
            if let Err(error) = messenger.tell(&runner.host, text, None) {
                tracing::warn!(%error, "can't tell something to the human");
            }
        }
    }

    /// Sends a message of a colleague with all the plugins that are ready.
    fn notify(&self, colleague: Uuid, text: &str) -> Result<String, BoxError> {
        let author = self.find_colleague(colleague)?;
        let ready = self.ready_messengers();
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
    /// The tools of the plugins that a colleague can use for now.
    pub(super) fn plugin_skills(&self, colleague: Uuid) -> Vec<Box<dyn Skill>> {
        // Not locked while the store is read.
        let running = lock(&self.plugins.running).clone();
        let mut skills: Vec<Box<dyn Skill>> = Vec::new();
        let mut runners = sorted(&running);
        runners.retain(|runner| runner.is_for(Some(colleague)));
        for runner in runners {
            for (tool, name, access) in runner.tools() {
                if access == ToolAccess::Off {
                    continue;
                }
                let description = match &tool.input {
                    Some(schema) => format!(
                        "{}\nThe input is a JSON object that follows this schema: {schema}\n",
                        tool.description
                    ),
                    None => tool.description,
                };
                skills.push(Box::new(PluginSkill {
                    name,
                    description: runner.about(&description),
                    runner: Arc::clone(runner),
                    tool: tool.name,
                    requires_approval: access == ToolAccess::Ask,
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
    /// What colleagues see of it.
    info: SignalInfo,
}

impl PluginWatch {
    pub(super) fn info(&self) -> SignalInfo {
        self.info.clone()
    }

    pub(super) fn is_for(&self, colleague: Option<Uuid>) -> bool {
        self.runner.is_for(colleague)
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

/// A tool of an account.
struct PluginSkill {
    runner: Arc<Runner>,
    tool: String,
    requires_approval: bool,
    /// What colleagues see of it.
    name: String,
    description: String,
}

impl Skill for PluginSkill {
    fn name(&self) -> &str {
        &self.name
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn requires_approval(&self) -> bool {
        self.requires_approval
    }

    fn check(&self, input: &str) -> Result<(), BoxError> {
        let checked = self
            .runner
            .plugin
            .check(&self.runner.host, &self.tool, input);
        checked.map_err(|error| error.to_string().into())
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        let done = self.runner.plugin.run(&self.runner.host, &self.tool, input);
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
    /// The id of the account.
    account: String,
    settings: Settings,
    keeps: bool,
    is_stopped: Arc<AtomicBool>,
}

impl PluginHost {
    fn setting(&self, key: &str) -> String {
        self.settings.get(key).cloned().unwrap_or_default()
    }

    fn mailbox(&self) -> Result<Mail, Trouble> {
        let address = self.setting("address");
        let user = self.settings.get("user").unwrap_or(&address).clone();
        Mail::new(MailAccount {
            address,
            user,
            password: self.setting("password"),
            imap: self.setting("imap"),
            smtp: self.setting("smtp"),
        })
    }

    /// The name of a tool or signal for colleagues: accounts must not share any, and models
    /// only accept some characters.
    fn named(&self, name: &str) -> String {
        let suffix = self.account.strip_prefix(&self.manifest.id);
        let suffix = suffix.unwrap_or_default();
        let is_accepted = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        let mut name = name.replace(|c| !is_accepted(c), "_");
        name.truncate(MAX_TOOL_NAME.saturating_sub(suffix.len()));
        format!("{name}{suffix}")
    }
}

fn explain(trouble: &Trouble) -> Problem {
    // The details are for developers.
    tracing::debug!(%trouble, "a mailbox can't be used");
    let trouble = match trouble {
        Trouble::Address(text) => MailTrouble::Address(text.clone()),
        Trouble::Server(text) => MailTrouble::Server(text.clone()),
        Trouble::Unreachable { host, .. } => MailTrouble::Unreachable(host.clone()),
        Trouble::Refused { host, .. } => MailTrouble::Refused(host.clone()),
    };
    trouble.explain()
}

fn untranslated(error: BoxError) -> Problem {
    Problem(Text::untranslated(error.to_string()))
}

impl Host for PluginHost {
    fn post(&self, url: &str, body: &Value) -> Result<Answer, Problem> {
        self.network
            .ask(&self.manifest, &self.settings, url, Some(Body::Json(body)))
    }

    fn patch(&self, url: &str, body: &Value) -> Result<Answer, Problem> {
        self.network
            .ask(&self.manifest, &self.settings, url, Some(Body::Patch(body)))
    }

    fn exchange(&self, request: &Request<'_>) -> Result<Reply, Problem> {
        self.network
            .exchange(&self.manifest, &self.settings, request)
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

    fn end(&self, url: &str, size: usize) -> Result<Answer, Problem> {
        self.network.end(&self.manifest, &self.settings, url, size)
    }

    fn value(&self, key: &str) -> Option<String> {
        let mut settings = self.manifest.settings.iter();
        let setting = settings.find(|setting| setting.key == key)?;
        let is_secret = setting.kind == SettingKind::Secret;
        self.settings.get(key).filter(|_| !is_secret).cloned()
    }

    fn account(&self) -> Result<String, Problem> {
        Network::account(&self.manifest, &self.settings)
    }

    fn mail(&self, request: MailRequest<'_>) -> Result<String, Problem> {
        let done = match request {
            // Explained to the human, unlike the others.
            MailRequest::Check => {
                let mail = self.mailbox().map_err(|trouble| explain(&trouble))?;
                mail.check().map_err(|trouble| explain(&trouble))?;
                return Ok(self.setting("address"));
            }
            MailRequest::CheckDraft(input) => Mail::check_draft(input).map(|()| String::new()),
            MailRequest::List(input) => self.mailbox()?.list(input),
            MailRequest::Read(input) => self.mailbox()?.read(input),
            MailRequest::Send(input) => self.mailbox()?.send(input).map(|()| "mail sent".into()),
        };
        done.map_err(untranslated)
    }

    fn new_mails(&self, since: Option<&str>) -> Result<::plugins::News, Problem> {
        let (position, text) = self.mailbox()?.news(since).map_err(untranslated)?;
        Ok(::plugins::News { position, text })
    }

    fn load(&self, key: &str) -> Result<Option<String>, Problem> {
        if !self.keeps {
            return Ok(None);
        }
        Ok(lock(&self.store).plugin_state(&self.account, key)?)
    }

    fn save(&self, key: &str, value: &str) -> Result<(), Problem> {
        let mut store = lock(&self.store);
        if !self.keeps || self.is_stopped.load(Ordering::Acquire) {
            let text = Text::untranslated("this connector is stopped");
            return Err(Problem(text.with("fr", "ce connecteur est arrêté")));
        }
        Ok(store.save_plugin_state(&self.account, key, value)?)
    }
}
