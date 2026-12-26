//! What all colleagues can spend together each month. The human is alerted before this is
//! reached, once a month.

use std::time::SystemTime;

use protocol::{Budget, BudgetAlert, Text};
use store::{Store, StoreError};

use super::signals::OWNER;
use super::spending::{self, NANOS_PER_MICRO};
use super::worker::Order;
use super::{Supervisor, SupervisorError, Update, lock};

/// Under which names this is kept, among what the server remembers.
const MONTHLY: &str = "budget.monthly";
const ALERT: &str = "budget.alert";
/// The month and the level of the last alert, such as `2027-01-01 1`.
const TOLD: &str = "budget.told";

/// Written instead of a number if there is none.
const NONE: &str = "none";
/// From which percentage to alert, unless the human chose another one.
const DEFAULT_ALERT: u8 = 80;

/// What was reached, from the least to the most serious.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    Fine = 0,
    Alert = 1,
    Reached = 2,
}

impl Supervisor {
    /// Changes what all colleagues can spend together each month, and when to alert the
    /// human. If they were stopped by the previous limit, they go on at once unless they are
    /// over the new one.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::InvalidBudget`], [`SupervisorError::Store`], or
    /// [`SupervisorError::UnknownPrice`] as the limit would have no effect.
    pub fn set_budget(&self, new: Budget) -> Result<Budget, SupervisorError> {
        if new.alert.is_some_and(|alert| !(1..=99).contains(&alert)) {
            return Err(SupervisorError::InvalidBudget);
        }
        let _assigning = lock(&self.assigning);
        if new.monthly.is_some() {
            self.check_all_prices()?;
        }
        let new = Budget {
            monthly: new.monthly.map(|monthly| monthly.min(protocol::MAX_CAP)),
            ..new
        };
        let text = |number: Option<u64>| number.map_or_else(|| NONE.into(), |it| it.to_string());
        let mut store = self.store();
        store.save_plugin_state(OWNER, MONTHLY, &text(new.monthly))?;
        store.save_plugin_state(OWNER, ALERT, &text(new.alert.map(u64::from)))?;
        // The human sees it while changing this: no need for an alert.
        let now = SystemTime::now();
        let level = alert(&store, now)?.map_or(Level::Fine, level);
        store.save_plugin_state(OWNER, TOLD, &told(now, level))?;
        drop(store);

        for worker in self.workers().values() {
            // No need to wait.
            drop(worker.handle().send(Order::ReconsiderBudget));
        }
        self.publish(Update::Everything);
        Ok(new)
    }

    /// What the human should know about the budget of the month, if it is almost spent.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Store`].
    pub fn budget_alert(&self) -> Result<Option<BudgetAlert>, SupervisorError> {
        Ok(alert(&self.store(), SystemTime::now())?)
    }

    /// Alerts the human if the budget is almost spent, or spent, and this is new.
    pub(super) fn watch_budget(&self, now: SystemTime) {
        if let Err(error) = self.try_watch_budget(now) {
            tracing::error!(%error, "can't tell whether the budget is spent");
        }
    }

    fn try_watch_budget(&self, now: SystemTime) -> Result<(), SupervisorError> {
        let mut store = self.store();
        let Some(alert) = alert(&store, now)? else {
            return Ok(());
        };
        let level = level(alert);
        let known = store.plugin_state(OWNER, TOLD)?.unwrap_or_default();
        let is_told = |level| known == told(now, level);
        if is_told(level) || is_told(Level::Reached) {
            return Ok(());
        }
        // Before: rather none than two.
        store.save_plugin_state(OWNER, TOLD, &told(now, level))?;
        drop(store);
        self.publish(Update::Everything);
        self.tell(&text(alert));
        Ok(())
    }
}

/// What the human chose.
pub(super) fn read(store: &Store) -> Result<Budget, StoreError> {
    let number = |key| -> Result<Option<Option<u64>>, StoreError> {
        let kept = store.plugin_state(OWNER, key)?;
        Ok(kept.map(|kept| kept.parse().ok()))
    };
    Ok(Budget {
        monthly: number(MONTHLY)?.flatten(),
        alert: match number(ALERT)? {
            Some(alert) => alert.and_then(|alert| alert.try_into().ok()),
            None => Some(DEFAULT_ALERT),
        },
    })
}

/// Whether nobody can spend anything more this month.
pub(super) fn is_spent(store: &Store, now: SystemTime) -> Result<bool, StoreError> {
    let Some(monthly) = read(store)?.monthly else {
        return Ok(false);
    };
    let spent = store.spent_by_all(spending::start_of_month(now))?;
    Ok(spent >= monthly * NANOS_PER_MICRO)
}

fn alert(store: &Store, now: SystemTime) -> Result<Option<BudgetAlert>, StoreError> {
    let budget = read(store)?;
    let Some(monthly) = budget.monthly else {
        return Ok(None);
    };
    let spent = store.spent_by_all(spending::start_of_month(now))? / NANOS_PER_MICRO;
    let share = u64::from(budget.alert.unwrap_or(100));
    // Both are far from the limit: `monthly` is at most `MAX_CAP`.
    let is_near = spent.saturating_mul(100) >= monthly * share;
    Ok(is_near.then_some(BudgetAlert { spent, monthly }))
}

fn level(alert: BudgetAlert) -> Level {
    match alert.is_reached() {
        true => Level::Reached,
        false => Level::Alert,
    }
}

fn told(now: SystemTime, level: Level) -> String {
    format!("{} {}", spending::date(now).first_of_month(), level as u8)
}

fn text(alert: BudgetAlert) -> Text {
    let amount = |micros: u64| {
        let cents = micros / 10_000;
        (cents / 100, cents % 100)
    };
    let (spent, cents) = amount(alert.spent);
    let (monthly, monthly_cents) = amount(alert.monthly);
    let (english, french) = match level(alert) {
        Level::Reached => (
            "The budget of the month is spent: your colleagues stop until next month, or until \
             you raise it in Administration.",
            "Le budget du mois est atteint : vos collègues s'arrêtent jusqu'au mois prochain, ou \
             jusqu'à ce que vous l'augmentiez dans Administration.",
        ),
        _ => (
            "The budget of the month is almost spent.",
            "Le budget du mois est bientôt atteint.",
        ),
    };
    Text::untranslated(format!(
        "{english} ${spent}.{cents:02} of ${monthly}.{monthly_cents:02}"
    ))
    .with(
        "fr",
        format!("{french} {spent},{cents:02} $ sur {monthly},{monthly_cents:02} $"),
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use engine::{Colleague, Mission, Snapshot, State};
    use store::Expense;
    use uuid::Uuid;

    use super::*;

    #[test]
    fn the_human_is_told_in_its_language() {
        let near = text(BudgetAlert {
            spent: 8_050_000,
            monthly: 10_000_000,
        });
        assert!(near.get("en").ends_with("almost spent. $8.05 of $10.00"));
        assert!(near.get("fr").ends_with("atteint. 8,05 $ sur 10,00 $"));
        let reached = text(BudgetAlert {
            spent: 10_000_000,
            monthly: 10_000_000,
        });
        assert!(reached.get("en").contains("stop until next month"));
    }

    #[test]
    fn only_this_month_counts() {
        let path = std::env::temp_dir().join(format!("api-budget-{}.db", Uuid::new_v4()));
        let mut store = Store::open(&path).unwrap();
        let ada = Colleague::new("Ada").unwrap();
        store.save_colleague(&ada).unwrap();
        let chat = Mission::conversation(ada.id(), "Help").unwrap();
        let chat_id = chat.id();
        let snapshot = Snapshot::new(chat, State::Idle, Vec::new());
        store.save(&snapshot).unwrap();
        store.save_plugin_state(OWNER, MONTHLY, "1000000").unwrap();
        let now = SystemTime::now();
        let start = spending::start_of_month(now);
        let mut spend = |at, micros: u64| {
            let expense = Expense {
                model: "test".into(),
                input: 1,
                cached_input: 0,
                output: 1,
                cost: Some(micros * NANOS_PER_MICRO),
            };
            store.save_expense(at, chat_id, &expense).unwrap();
            (alert(&store, now).unwrap(), is_spent(&store, now).unwrap())
        };
        assert_eq!(
            spend(start - Duration::from_secs(3600), 5_000_000),
            (None, false)
        );
        assert_eq!(spend(now, 799_999), (None, false));
        let (near, spent) = spend(now, 1);
        assert_eq!((near.map(level), spent), (Some(Level::Alert), false));
        let (reached, spent) = spend(now, 200_000);
        assert_eq!((reached.map(level), spent), (Some(Level::Reached), true));
        drop(store);
        let _ = std::fs::remove_file(path);
    }
}
