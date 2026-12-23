//! Runs plugins: what the human writes with them goes to the general channel, and
//! what colleagues write there goes to them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, SystemTime};

use ::plugins::{Answer, Host, Manifest, Network, Plugin, Problem};
use engine::{BoxError, Skill};
use protocol::{PluginSetting, PluginStatus, Text, Update};
use serde_json::Value;
use store::Store;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use uuid::Uuid;

use super::{Supervisor, SupervisorError, lock};

const MIN_PAUSE: Duration = Duration::from_secs(5);
const MAX_PAUSE: Duration = Duration::from_secs(60);
/// How often a pause checks whether the plugin is stopped.
const PAUSE_STEP: Duration = Duration::from_millis(200);
/// How many messages are looked at to find the new ones.
const LAST_MESSAGES: usize = 200;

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
            is_stopped: Arc::clone(&is_stopped),
            host: PluginHost {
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

        let receiver = Arc::clone(&runner);
        thread::spawn(move || receiver.receive());
        let started = SystemTime::now();
        thread::spawn(move || runner.send(updates, started));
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

/// A plugin at work, in two threads: one waits for messages, the other sends them.
struct Runner {
    supervisor: Weak<Supervisor>,
    plugin: Arc<dyn Plugin>,
    host: PluginHost,
    status: Mutex<PluginStatus>,
    is_stopped: Arc<AtomicBool>,
}

impl Runner {
    fn is_stopped(&self) -> bool {
        self.is_stopped.load(Ordering::Acquire)
    }

    fn receive(&self) {
        let mut pause = MIN_PAUSE;
        while !self.is_stopped() {
            match self.receive_once() {
                Ok(()) => pause = MIN_PAUSE,
                Err(error) => {
                    self.failed(&error);
                    self.pause(&mut pause);
                }
            }
        }
    }

    fn receive_once(&self) -> Result<(), Problem> {
        self.set_status(self.plugin.status(&self.host)?);
        for text in self.plugin.receive(&self.host)? {
            let Some(supervisor) = self.supervisor.upgrade() else {
                return Ok(());
            };
            if self.is_stopped() {
                return Ok(());
            }
            let problem = match supervisor.announce(&text) {
                Ok((_, recipients)) if !recipients.is_empty() => continue,
                Ok(_) => unheard(),
                Err(SupervisorError::Engine(_)) => refused(),
                Err(error) => return Err(error.into()),
            };
            self.plugin.tell(&self.host, &problem)?;
        }
        Ok(())
    }

    /// Sends what colleagues write from now on.
    fn send(&self, mut updates: Receiver<Update>, started: SystemTime) {
        // By time and author: a message may be older than one already sent, if its
        // author was slower.
        let mut seen = HashSet::new();
        loop {
            match updates.blocking_recv() {
                Ok(Update::General) | Err(RecvError::Lagged(_)) => {}
                Ok(_) if self.is_stopped() => return,
                Ok(_) => continue,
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
                    self.insist(&author, &text);
                }
                if self.is_stopped() {
                    return;
                }
            }
        }
    }

    /// Tries to send a message until it works.
    fn insist(&self, author: &str, text: &str) {
        let mut pause = MIN_PAUSE;
        while !self.is_stopped() {
            match self.plugin.send(&self.host, author, text) {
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
                 The input is the message, in plain text without Markdown: it must be clear on \
                 its own. Your name is added to it.",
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
        let mut sent = Vec::new();
        let mut last_error = None;
        for runner in ready {
            match runner.plugin.send(&runner.host, author.name(), text) {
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
    store: Arc<Mutex<Store>>,
    network: Network,
    manifest: Manifest,
    settings: Settings,
    keeps: bool,
    is_stopped: Arc<AtomicBool>,
}

impl Host for PluginHost {
    fn post(&self, url: &str, body: &Value) -> Result<Answer, Problem> {
        self.network.post(&self.manifest, &self.settings, url, body)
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
