//! When colleagues are on leave: they decide nothing, in their conversation and all their
//! missions, until they are back. What they were doing is kept, and what is written to them
//! meanwhile too.

use jiff::ZonedDateTime;
use jiff::civil::Date;
use protocol::Leave;
use store::StoreError;
use uuid::Uuid;

use super::worker::Order;
use super::{ColleagueView, Supervisor, SupervisorError, Update, lock};

impl Supervisor {
    /// Puts a colleague on leave, or ends its leave if `leave` is `None`. If it is busy, it
    /// stops after its current step. Once back, it goes on with what it was doing.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownColleague`], [`SupervisorError::InvalidLeave`] if it would
    /// already be back, or [`SupervisorError::Store`].
    pub fn set_leave(
        &self,
        id: Uuid,
        leave: Option<Leave>,
    ) -> Result<ColleagueView, SupervisorError> {
        let _assigning = lock(&self.assigning);
        self.find_colleague(id)?;
        if leave.is_some_and(|leave| is_over(leave, today())) {
            return Err(SupervisorError::InvalidLeave);
        }
        let stored = leave.map(|leave| store::Leave {
            back: leave.back.map(|back| back.to_string()),
        });
        self.store().save_leave(id, stored.as_ref())?;
        if leave.is_none() {
            self.call_back(id)?;
        }
        self.publish(Update::Everything);
        self.colleague(id)
    }

    /// Ends the leaves of those who are back.
    pub(super) fn end_leaves(&self, now: &ZonedDateTime) {
        if let Err(error) = self.try_end_leaves(now.date()) {
            tracing::error!(%error, "can't end the leaves of colleagues");
        }
    }

    fn try_end_leaves(&self, today: Date) -> Result<(), SupervisorError> {
        let _assigning = lock(&self.assigning);
        let mut leaves = self.store().leaves()?;
        leaves.retain(|_, leave| is_over(read(leave), today));
        for id in leaves.keys() {
            self.store().save_leave(*id, None)?;
            self.call_back(*id)?;
        }
        if !leaves.is_empty() {
            self.publish(Update::Everything);
        }
        Ok(())
    }

    /// Lets the agents of a colleague act at once, rather than when they look again.
    fn call_back(&self, id: Uuid) -> Result<(), SupervisorError> {
        let mut missions = self.store().missions()?;
        missions.retain(|overview| overview.mission.colleague_id() == Some(id));
        for overview in missions {
            if let Some(worker) = self.workers().get(&overview.mission.id()) {
                // No need to wait.
                drop(worker.handle().send(Order::LookAgain));
            }
        }
        Ok(())
    }
}

/// The leave of a colleague, if it is on leave now.
pub(super) fn current(leave: &store::Leave) -> Option<Leave> {
    Some(read(leave)).filter(|leave| !is_over(*leave, today()))
}

/// Whether a colleague must do nothing for now.
pub(super) fn is_away(store: &store::Store, colleague: Uuid) -> bool {
    let is_away = || {
        let leave = store.leave(colleague)?;
        Ok::<_, StoreError>(leave.as_ref().and_then(current).is_some())
    };
    is_away().unwrap_or_else(|error| {
        // The agent stops anyway if it can't be saved.
        tracing::error!(%error, "can't read whether a colleague is on leave");
        false
    })
}

fn read(leave: &store::Leave) -> Leave {
    let back = leave.back.as_deref();
    Leave {
        back: back.and_then(|back| back.parse().ok()),
    }
}

fn is_over(leave: Leave, today: Date) -> bool {
    leave.back.is_some_and(|back| back <= today)
}

fn today() -> Date {
    ZonedDateTime::now().date()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn leaves_end_the_day_the_colleague_is_back() {
        let leave = |back: Option<&str>| {
            let back = back.map(str::to_owned);
            read(&store::Leave { back })
        };
        let monday = date(2027, 1, 4);
        assert!(!is_over(leave(Some("2027-01-05")), monday));
        assert!(is_over(leave(Some("2027-01-04")), monday));
        assert!(is_over(leave(Some("2026-12-31")), monday));
        assert!(!is_over(leave(None), monday));
    }
}
