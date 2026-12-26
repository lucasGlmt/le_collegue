//! Looks for what happens outside, and wakes up the agents that follow it. This asks
//! nothing to models.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use engine::{BoxError, News, SignalInfo, Watch};
use jiff::ZonedDateTime;
use uuid::Uuid;

use super::plugins::PluginWatch;
use super::worker::{Order, Worker};
use super::{Supervisor, lock};

/// Under which name the positions of the server's own watches are kept, among those of
/// plugins.
pub(super) const OWNER: &str = "server";
/// After failures, how many times longer than usual the pause can be: servers may block
/// those who insist.
const MAX_SLOWDOWN: u32 = 64;

/// Something to look at, which remembers where it stopped.
enum Source {
    Server(Arc<dyn Watch>),
    Plugin(PluginWatch),
}

impl Source {
    /// Whether a colleague can follow it.
    fn is_for(&self, colleague: Option<Uuid>) -> bool {
        match self {
            Self::Server(_) => true,
            Self::Plugin(watch) => watch.is_for(colleague),
        }
    }

    fn info(&self) -> SignalInfo {
        match self {
            Self::Server(watch) => SignalInfo {
                name: watch.name().into(),
                description: watch.description().into(),
            },
            Self::Plugin(watch) => watch.info(),
        }
    }

    /// Finds what happened since this position.
    fn find(&self, since: Option<&str>) -> Result<News, BoxError> {
        match self {
            Self::Server(watch) => watch.look(since),
            Self::Plugin(watch) => watch.find(since),
        }
    }

    /// Where it stopped last time.
    fn position(&self, supervisor: &Supervisor) -> Result<Option<String>, BoxError> {
        match self {
            Self::Server(watch) => Ok(supervisor.store().plugin_state(OWNER, watch.name())?),
            Self::Plugin(watch) => watch.position(),
        }
    }

    fn remember(&self, supervisor: &Supervisor, position: &str) -> Result<(), BoxError> {
        match self {
            Self::Server(watch) => {
                let mut store = supervisor.store();
                Ok(store.save_plugin_state(OWNER, watch.name(), position)?)
            }
            Self::Plugin(watch) => watch.remember(position),
        }
    }
}

/// When to look again at a source that fails.
struct Failing {
    slowdown: u32,
    next: Instant,
}

impl Supervisor {
    fn sources(&self) -> Vec<Source> {
        let server = self.factory.watches().into_iter().map(Source::Server);
        let plugins = self.plugins.watches().into_iter().map(Source::Plugin);
        server.chain(plugins).collect()
    }

    /// What a colleague can follow for now.
    pub(super) fn signals(&self, colleague: Option<Uuid>) -> Vec<SignalInfo> {
        let mut sources = self.sources();
        sources.retain(|source| source.is_for(colleague));
        sources.iter().map(Source::info).collect()
    }

    /// Looks at all sources regularly in a new thread, until the sender is dropped.
    pub(super) fn watch(&self) -> Sender<()> {
        let (sender, stopped) = mpsc::channel();
        let supervisor = self.itself.clone();
        let pause = self.factory.watch_pause();
        thread::spawn(move || {
            let mut failing = HashMap::new();
            loop {
                match supervisor.upgrade() {
                    Some(supervisor) => {
                        // Sources may take long to answer.
                        let now = ZonedDateTime::now();
                        supervisor.end_leaves(&now);
                        supervisor.leave_if_idle(SystemTime::now());
                        supervisor.watch_budget(SystemTime::now());
                        // What happens meanwhile is found once they are back.
                        if !supervisor.is_everyone_away() {
                            supervisor.start_rounds(&now);
                            supervisor.look(pause, &mut failing);
                        }
                    }
                    None => return,
                }
                match stopped.recv_timeout(pause) {
                    Err(RecvTimeoutError::Timeout) => {}
                    _ => return,
                }
            }
        });
        sender
    }

    fn look(&self, pause: Duration, failing: &mut HashMap<String, Failing>) {
        for source in self.sources() {
            let name = source.info().name;
            if failing.get(&name).is_some_and(|f| Instant::now() < f.next) {
                continue;
            }
            match self.look_at(&source, &name) {
                Ok(()) => {
                    failing.remove(&name);
                }
                Err(error) => {
                    let slowdown = failing.get(&name).map_or(1, |f| f.slowdown * 2);
                    let slowdown = slowdown.min(MAX_SLOWDOWN);
                    if slowdown == 1 {
                        tracing::warn!(signal = name, %error, "can't look for news, trying again");
                    }
                    let next = Instant::now() + pause * slowdown;
                    failing.insert(name, Failing { slowdown, next });
                }
            }
        }
    }

    fn look_at(&self, source: &Source, name: &str) -> Result<(), BoxError> {
        let since = source.position(self)?;
        let news = source.find(since.as_deref())?;

        // Locked so that agents don't stop in between: the news would be lost.
        let watching = lock(&self.watching);
        if watching.is_none() {
            return Ok(());
        }
        if since.as_ref() != Some(&news.position) {
            source.remember(self, &news.position)?;
        }
        if let Some(text) = news.text {
            self.signal(name, &text);
        }
        Ok(())
    }

    /// Tells all agents. Those that don't follow this signal ignore it.
    fn signal(&self, name: &str, text: &str) {
        let handles: Vec<_> = lock(&self.workers).values().map(Worker::handle).collect();
        for handle in handles {
            // Without waiting: they may be busy for long.
            drop(handle.send(Order::Signal {
                name: name.into(),
                text: text.into(),
            }));
        }
    }
}
