//! Sends all colleagues on leave once the human has done nothing for some days, not to spend
//! anything for nobody. A message calls them back.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::{Duration, SystemTime};

use jiff::Timestamp;
use protocol::{AutoLeave, MAX_IDLE_DAYS};
use store::{Store, StoreError};

use super::signals::OWNER;
use super::worker::Order;
use super::{Supervisor, SupervisorError, Update};

/// Under which names this is kept, among what the server remembers.
const DAYS: &str = "leave.idle-days";
const SEEN: &str = "leave.seen";
const EVERYONE: &str = "leave.everyone";

/// Written instead of a number of days if colleagues never go on leave by themselves.
const NEVER: &str = "never";
const DEFAULT_DAYS: u32 = 5;

/// How precisely the last activity is kept.
const PRECISION: i64 = 60;

/// What is known of the human.
pub(super) struct Idle {
    /// When it last did something, in seconds since the epoch.
    seen: AtomicI64,
    /// Whether everyone is on leave because of that.
    is_everyone_away: AtomicBool,
}

impl Idle {
    /// Without anything known, the human is there now.
    pub(super) fn read(store: &Store) -> Result<Self, StoreError> {
        let seen = store.plugin_state(OWNER, SEEN)?;
        let seen = seen.and_then(|seen| seen.parse().ok());
        let everyone = store.plugin_state(OWNER, EVERYONE)?;
        Ok(Self {
            seen: AtomicI64::new(seen.unwrap_or_else(|| Timestamp::now().as_second())),
            is_everyone_away: AtomicBool::new(everyone.is_some_and(|it| it == "true")),
        })
    }

    pub(super) fn is_everyone_away(&self) -> bool {
        self.is_everyone_away.load(Ordering::SeqCst)
    }
}

impl Supervisor {
    /// Whether all colleagues are on leave because the human did nothing for long.
    pub fn is_everyone_away(&self) -> bool {
        self.idle.is_everyone_away()
    }

    /// Remembers that the human just did something. This calls nobody back: see
    /// [`call_everyone_back`](Self::call_everyone_back).
    pub fn saw_human(&self) {
        let now = Timestamp::now().as_second();
        let before = self.idle.seen.load(Ordering::SeqCst);
        // The clock may have been changed.
        if (before..before.saturating_add(PRECISION)).contains(&now) {
            return;
        }
        self.idle.seen.store(now, Ordering::SeqCst);
        self.keep(SEEN, &now.to_string());
    }

    /// Ends the leave of all colleagues, if they were sent there because the human did
    /// nothing. Those that the human sent on leave stay there.
    pub fn call_everyone_back(&self) {
        self.saw_human();
        if !self.idle.is_everyone_away.swap(false, Ordering::SeqCst) {
            return;
        }
        self.keep(EVERYONE, "false");
        for worker in self.workers().values() {
            // No need to wait.
            drop(worker.handle().send(Order::LookAgain));
        }
        self.publish(Update::Everything);
    }

    /// Sends all colleagues on leave if the human did nothing for too long.
    pub(super) fn leave_if_idle(&self, now: SystemTime) {
        if let Err(error) = self.try_leave_if_idle(now) {
            tracing::error!(%error, "can't tell whether the human is still there");
        }
    }

    fn try_leave_if_idle(&self, now: SystemTime) -> Result<(), SupervisorError> {
        let Some(days) = self.auto_leave()?.days else {
            return Ok(());
        };
        let seconds = self.idle.seen.load(Ordering::SeqCst);
        let seen = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds.try_into().unwrap_or(0));
        let idle = now.duration_since(seen).unwrap_or_default();
        let is_idle = idle >= Duration::from_secs(u64::from(days) * 24 * 3600);
        if !is_idle || self.is_everyone_away() || self.store().colleagues()?.is_empty() {
            return Ok(());
        }
        tracing::info!(days, "nobody is there anymore: colleagues go on leave");
        self.idle.is_everyone_away.store(true, Ordering::SeqCst);
        self.keep(EVERYONE, "true");
        self.publish(Update::Everything);
        Ok(())
    }

    /// After how long without the human all colleagues go on leave.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Store`].
    pub fn auto_leave(&self) -> Result<AutoLeave, SupervisorError> {
        let days = self.store().plugin_state(OWNER, DAYS)?;
        Ok(AutoLeave {
            days: match days.as_deref() {
                Some(NEVER) => None,
                Some(days) => Some(days.parse().unwrap_or(DEFAULT_DAYS)),
                None => Some(DEFAULT_DAYS),
            },
        })
    }

    /// Changes after how long without the human all colleagues go on leave. Those already
    /// there wait for a message.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::InvalidIdleDays`] or [`SupervisorError::Store`].
    pub fn set_auto_leave(&self, new: AutoLeave) -> Result<AutoLeave, SupervisorError> {
        if new
            .days
            .is_some_and(|days| !(1..=MAX_IDLE_DAYS).contains(&days))
        {
            return Err(SupervisorError::InvalidIdleDays);
        }
        let days = new
            .days
            .map_or_else(|| NEVER.into(), |days| days.to_string());
        self.store().save_plugin_state(OWNER, DAYS, &days)?;
        self.publish(Update::Everything);
        Ok(new)
    }

    fn keep(&self, key: &str, value: &str) {
        if let Err(error) = self.store().save_plugin_state(OWNER, key, value) {
            tracing::error!(%error, "can't remember whether the human is there");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Instant;

    use engine::{BoxError, Brain, Channel, Context, Decision, Event, Mission, Skill, State};
    use uuid::Uuid;

    use super::*;
    use crate::{Action, AgentFactory, Meter};

    /// Always sleeps.
    struct Sleepy;

    impl Brain for Sleepy {
        fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
            let hour = Duration::from_secs(3600);
            Ok(Decision::SleepUntil(context.now + hour))
        }
    }

    impl AgentFactory for Sleepy {
        fn brain(&self, _: Option<&str>, _: Meter) -> Result<Box<dyn Brain>, BoxError> {
            Ok(Box::new(Self))
        }

        fn skills(&self, _: &Mission) -> Vec<Box<dyn Skill>> {
            Vec::new()
        }

        // The real clock must not interfere.
        fn watch_pause(&self) -> Duration {
            Duration::from_secs(3600)
        }
    }

    fn start(directory: &Path) -> std::sync::Arc<Supervisor> {
        let store = Store::open(directory.join("test.db")).unwrap();
        Supervisor::start(store, Sleepy).unwrap()
    }

    #[test]
    fn everyone_leaves_without_the_human_until_a_message() {
        let directory = std::env::temp_dir().join(format!("api-idle-{}", Uuid::new_v4()));
        let supervisor = start(&directory);
        let after = |days: u64| SystemTime::now() + Duration::from_secs(days * 24 * 3600 + 1);
        // There is nobody to send on leave.
        supervisor.leave_if_idle(after(5));
        assert!(!supervisor.is_everyone_away());
        let ada = supervisor.create_colleague("Ada", "", None).unwrap();
        let bob = supervisor.create_colleague("Bob", "", None).unwrap();
        let away = protocol::Leave { back: None };
        supervisor
            .set_leave(bob.colleague.id(), Some(away))
            .unwrap();
        let talk = ada.conversation.overview.mission.id();

        supervisor.leave_if_idle(after(4));
        assert!(!supervisor.is_everyone_away());
        supervisor.set_auto_leave(AutoLeave { days: None }).unwrap();
        supervisor.leave_if_idle(after(400));
        assert!(!supervisor.is_everyone_away());
        supervisor
            .set_auto_leave(AutoLeave { days: Some(2) })
            .unwrap();
        supervisor.leave_if_idle(after(2));
        assert!(supervisor.is_everyone_away());
        assert!(supervisor.mission(talk).unwrap().away);

        // Even after a restart. Being there is not enough to call them back.
        assert!(supervisor.stop(Duration::from_secs(5)));
        drop(supervisor);
        let supervisor = start(&directory);
        supervisor.saw_human();
        assert!(supervisor.is_everyone_away());
        let say = Action::Say {
            text: "Hello".into(),
            channel: Channel::Private,
        };
        let view = supervisor.act(talk, say).unwrap();
        assert!(view.away && view.overview.state == State::Ready);

        let (_, heard) = supervisor.announce("Hello").unwrap();
        // Bob was sent on leave by the human.
        assert_eq!(heard, [ada.colleague.id()]);
        assert!(!supervisor.is_everyone_away());
        let start = Instant::now();
        let has_slept = || {
            let journal = supervisor.journal(talk, 0, 100).unwrap();
            let mut events = journal.into_iter().map(|entry| entry.event);
            events.any(|event| matches!(event, Event::Slept { .. }))
        };
        while !has_slept() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        supervisor.leave_if_idle(after(1));
        assert!(!supervisor.is_everyone_away());
        assert!(supervisor.stop(Duration::from_secs(5)));
        let _ = std::fs::remove_dir_all(directory);
    }
}
