//! What agents cost, and the limits set by the human. Months and days are those
//! of the system's time zone.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};
use protocol::{Administration, Cap, ColleagueSpending, DaySpending, MissionSpending, Spent};
use store::{Expense, Store, StoreError};
use uuid::Uuid;

use super::worker::Order;
use super::{Meter, Supervisor, SupervisorError, Update, lock};
use super::{budget, computer};

/// How many days are detailed, today included.
const DAYS: i32 = 30;

/// Money is stored in billionths of a dollar, and exchanged in millionths.
pub(super) const NANOS_PER_MICRO: u64 = 1_000;

impl Supervisor {
    /// How agents are set up and what they cost.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Store`].
    pub fn administration(&self) -> Result<Administration, SupervisorError> {
        let now = ZonedDateTime::now();
        let today = now.date();
        let first_of_month = today.first_of_month();
        let first_day = today.saturating_sub((DAYS - 1).days());

        let auto_leave = self.auto_leave()?;
        let store = self.store();
        let spending = store.spending(start(first_day.min(first_of_month)))?;
        let caps = store.caps()?;
        let budget = budget::read(&store)?;
        let blocked = computer::read(&store)?;
        let known = store.colleagues()?;
        let missions = store.missions()?;
        let sites = store.sites()?;
        let accounts = store.accounts()?;
        drop(store);

        let mut days: BTreeMap<Date, Spent> = BTreeMap::new();
        for offset in 0..DAYS {
            days.insert(first_day.saturating_add(offset.days()), Spent::default());
        }
        let mut month = Spent::default();
        let mut by_colleague: HashMap<Option<Uuid>, Spent> = HashMap::new();
        let mut by_mission: HashMap<Uuid, Spent> = HashMap::new();
        // Added up before being rounded.
        for spending in spending {
            let date = date(spending.at);
            let add = |spent: &mut Spent| {
                spent.cost += spending.cost;
                spent.requests += spending.requests;
                spent.unpriced += spending.unpriced;
            };
            if let Some(day) = days.get_mut(&date) {
                add(day);
            }
            if date >= first_of_month {
                add(&mut month);
                add(by_colleague.entry(spending.colleague).or_default());
                if let Some(mission) = spending.mission {
                    add(by_mission.entry(mission).or_default());
                }
            }
        }

        let mut colleagues: Vec<_> = known
            .iter()
            .map(|colleague| ColleagueSpending {
                colleague_id: Some(colleague.id()),
                spent: rounded(by_colleague.remove(&Some(colleague.id()))),
                cap: caps.get(&colleague.id()).map(|cap| cap / NANOS_PER_MICRO),
            })
            .collect();
        if let Some(deleted) = by_colleague.remove(&None) {
            colleagues.push(ColleagueSpending {
                colleague_id: None,
                spent: rounded(Some(deleted)),
                cap: None,
            });
        }
        let mut missions: Vec<_> = missions
            .iter()
            .map(|overview| &overview.mission)
            .filter(|mission| !mission.is_conversation())
            .filter_map(|mission| {
                Some(MissionSpending {
                    mission_id: mission.id(),
                    objective: mission.objective().into(),
                    spent: rounded(Some(by_mission.remove(&mission.id())?)),
                })
            })
            .collect();
        missions.sort_by_key(|mission| std::cmp::Reverse(mission.spent.cost));

        Ok(Administration {
            version: env!("CARGO_PKG_VERSION").into(),
            setup: self.factory.setup(),
            sites,
            auto_leave: Some(auto_leave),
            budget: Some(budget),
            blocked_commands: Some(blocked),
            plugins: self.plugins.describe(&accounts),
            month: rounded(Some(month)),
            days: days
                .into_iter()
                .map(|(date, spent)| DaySpending {
                    date,
                    spent: rounded(Some(spent)),
                })
                .collect(),
            colleagues,
            missions,
        })
    }

    /// Changes what a colleague can spend each month. If it was stopped by the
    /// previous limit, it goes on at once unless it is over the new one.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownColleague`], [`SupervisorError::Store`], or
    /// [`SupervisorError::UnknownPrice`] as the limit would have no effect.
    pub fn set_cap(&self, id: Uuid, cap: Cap) -> Result<Cap, SupervisorError> {
        let _assigning = lock(&self.assigning);
        self.find_colleague(id)?;
        if cap.monthly.is_some() {
            self.check_prices(id)?;
        }
        let stored = cap
            .monthly
            .map(|cap| cap.min(protocol::MAX_CAP) * NANOS_PER_MICRO);
        self.store().save_cap(id, stored)?;

        let mut missions = self.store().missions()?;
        missions.retain(|overview| overview.mission.colleague_id() == Some(id));
        for overview in missions {
            if let Some(worker) = self.workers().get(&overview.mission.id()) {
                // No need to wait.
                drop(worker.handle().send(Order::ReconsiderBudget));
            }
        }
        self.publish(Update::Everything);
        Ok(Cap {
            monthly: stored.map(|cap| cap / NANOS_PER_MICRO),
        })
    }
}

/// Saves what a mission consumes.
pub(super) fn meter(store: &Arc<Mutex<Store>>, mission: Uuid) -> Meter {
    let store = Arc::clone(store);
    Box::new(move |expense: Expense| {
        let saved = lock(&store).save_expense(SystemTime::now(), mission, &expense);
        if let Err(error) = saved {
            tracing::error!(%mission, %error, "can't save what a mission spent");
        }
    })
}

/// Tells until when a colleague can't spend anything more, if so.
pub(super) fn budget(store: &Mutex<Store>, colleague: Uuid, now: SystemTime) -> Option<SystemTime> {
    let first_of_month = date(now).first_of_month();
    let exceeded = || {
        let store = lock(store);
        if budget::is_spent(&store, now)? {
            return Ok(true);
        }
        let Some(cap) = store.cap(colleague)? else {
            return Ok(false);
        };
        Ok::<_, StoreError>(store.spent(colleague, start(first_of_month))? >= cap)
    };
    match exceeded() {
        Ok(true) => Some(start(first_of_month.saturating_add(1.month()))),
        Ok(false) => None,
        Err(error) => {
            // The agent stops anyway if it can't be saved.
            tracing::error!(%error, "can't read what a colleague spent");
            None
        }
    }
}

pub(super) fn date(time: SystemTime) -> Date {
    Timestamp::try_from(time)
        .unwrap_or(Timestamp::MAX)
        .to_zoned_datetime(TimeZone::system())
        .date()
}

pub(super) fn start_of_month(now: SystemTime) -> SystemTime {
    start(date(now).first_of_month())
}

/// When a day starts.
fn start(date: Date) -> SystemTime {
    date.to_zoned_datetime(TimeZone::system())
        .ok()
        .and_then(|zoned| SystemTime::try_from(zoned.timestamp()).ok())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// From billionths to millionths.
fn rounded(spent: Option<Spent>) -> Spent {
    let mut spent = spent.unwrap_or_default();
    spent.cost = (spent.cost + NANOS_PER_MICRO / 2) / NANOS_PER_MICRO;
    spent
}
