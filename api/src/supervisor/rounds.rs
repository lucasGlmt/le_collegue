//! When colleagues look by themselves at what could help the human.

use jiff::ZonedDateTime;
use jiff::civil::{Time, Weekday};
use store::Round;
use uuid::Uuid;

use super::worker::{Order, Worker};
use super::{ColleagueView, Supervisor, SupervisorError, Update, lock};

/// How late a round can start, in minutes, if the server was stopped. Later, the human no
/// longer expects it.
const MAX_DELAY: u16 = 120;

impl Supervisor {
    /// Changes when a colleague looks by itself at what could help the human, from Monday
    /// to Friday, or stops it. If the time has passed today, it starts on the next day.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownColleague`] or [`SupervisorError::Store`].
    pub fn set_round(&self, id: Uuid, at: Option<Time>) -> Result<ColleagueView, SupervisorError> {
        let _assigning = lock(&self.assigning);
        self.find_colleague(id)?;
        let now = ZonedDateTime::now();
        let at = at.map(minutes);
        // Not at once: it would surprise the human.
        let is_passed = at.is_some_and(|at| at <= minutes(now.time()));
        let last = is_passed.then(|| now.date().to_string());
        self.store().save_round(id, at, last.as_deref())?;
        self.publish(Update::Everything);
        self.colleague(id)
    }

    /// Starts the rounds whose time has come. Colleagues who are busy make none today.
    pub(super) fn start_rounds(&self, now: &ZonedDateTime) {
        if let Err(error) = self.try_start_rounds(now) {
            tracing::error!(%error, "can't start the rounds of colleagues");
        }
    }

    fn try_start_rounds(&self, now: &ZonedDateTime) -> Result<(), SupervisorError> {
        // Locked so that agents don't stop in between.
        let watching = lock(&self.watching);
        let mut rounds = self.store().rounds()?;
        let leaves = self.store().leaves()?;
        rounds.retain(|id, round| is_due(round, now) && !leaves.contains_key(id));
        if rounds.is_empty() || watching.is_none() {
            return Ok(());
        }
        let missions = self.store().missions()?;
        for id in rounds.into_keys() {
            // Before: rather none than two.
            self.store().round_done(id, &now.date().to_string())?;
            let conversation = missions.iter().map(|overview| &overview.mission);
            let conversation = conversation
                .filter(|mission| mission.is_conversation())
                .find(|mission| mission.colleague_id() == Some(id));
            let handle = conversation
                .and_then(|mission| self.workers().get(&mission.id()).map(Worker::handle));
            if let Some(handle) = handle {
                // Without waiting: it may be busy for long.
                drop(handle.send(Order::StartRound));
            }
        }
        Ok(())
    }
}

fn is_due(round: &Round, now: &ZonedDateTime) -> bool {
    let date = now.date();
    let is_day_off = matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday);
    let delay = minutes(now.time()).checked_sub(round.at);
    !is_day_off
        && round.last.as_deref() != Some(&*date.to_string())
        && delay.is_some_and(|delay| delay <= MAX_DELAY)
}

fn minutes(time: Time) -> u16 {
    let minutes = i16::from(time.hour()) * 60 + i16::from(time.minute());
    minutes.unsigned_abs()
}

/// The reverse of [`minutes`].
pub(super) fn time(minutes: u16) -> Time {
    let part = |value: u16| i8::try_from(value).unwrap_or_default();
    Time::new(part(minutes / 60 % 24), part(minutes % 60), 0, 0).unwrap_or(Time::midnight())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use engine::{BoxError, Brain, Context, Decision, Event, Mission, Skill};
    use store::Store;

    use super::*;
    use crate::{AgentFactory, Meter};

    /// Speaks during its rounds only.
    struct Quiet;

    impl Brain for Quiet {
        fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
            Ok(match context.is_round {
                true => Decision::Say {
                    text: "Shall I?".into(),
                    channel: engine::Channel::Private,
                },
                false => Decision::Wait,
            })
        }
    }

    impl AgentFactory for Quiet {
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

    #[test]
    fn colleagues_make_one_round_a_day() {
        let directory = std::env::temp_dir().join(format!("api-rounds-{}", Uuid::new_v4()));
        let store = Store::open(directory.join("test.db")).unwrap();
        let supervisor = Supervisor::start(store, Quiet).unwrap();
        let ada = supervisor.create_colleague("Ada", "", None).unwrap();
        supervisor.create_colleague("Bob", "", None).unwrap();
        let (id, talk) = (ada.colleague.id(), ada.conversation.overview.mission.id());
        // Later today, whatever the time, or not before tomorrow.
        let view = supervisor.set_round(id, Some(time(540))).unwrap();
        assert_eq!(view.round, Some(time(540)));

        // Far enough for today not to count.
        for now in ["2031-01-06T09:00", "2031-01-06T09:01", "2031-01-07T09:00"] {
            let now: ZonedDateTime = format!("{now}[Europe/Paris]").parse().unwrap();
            supervisor.start_rounds(&now);
            let start = Instant::now();
            let is_resting = || {
                let journal = supervisor.journal(talk, 0, 100).unwrap();
                matches!(journal.last(), Some(entry) if entry.event == Event::Idled)
            };
            while !is_resting() {
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(5));
            }
            // For the second one, that must not start.
            std::thread::sleep(Duration::from_millis(50));
        }
        let journal = supervisor.journal(talk, 0, 100).unwrap();
        let mut events: Vec<_> = journal.into_iter().map(|entry| entry.event).collect();
        events.retain(|event| *event == Event::RoundStarted);
        assert_eq!(events.len(), 2);
        let views = supervisor.colleagues().unwrap();
        assert_eq!((views[0].unread, views[1].unread), (2, 0));

        assert!(supervisor.stop(Duration::from_secs(5)));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn rounds_start_once_a_working_day_unless_it_is_too_late() {
        let round = |last: Option<&str>| Round {
            at: 540,
            last: last.map(Into::into),
        };
        let is_due = |last, now: &str| {
            let now: ZonedDateTime = format!("{now}[Europe/Paris]").parse().unwrap();
            is_due(&round(last), &now)
        };
        // A Thursday.
        assert!(!is_due(None, "2026-12-24T08:59"));
        assert!(is_due(None, "2026-12-24T09:00"));
        assert!(is_due(Some("2026-12-23"), "2026-12-24T11:00"));
        assert!(!is_due(Some("2026-12-24"), "2026-12-24T09:01"));
        assert!(!is_due(None, "2026-12-24T11:01"));
        assert!(!is_due(None, "2026-12-26T09:00"));
        assert_eq!(time(540), Time::constant(9, 0, 0, 0));
        assert_eq!(minutes(time(1439)), 1439);
    }
}
