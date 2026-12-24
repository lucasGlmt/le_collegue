//! What an agent told the human it would do later.

use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Most promises that an agent can have at once.
pub const MAX_PROMISES: usize = 20;
/// Longest title of a promise, in characters.
pub const MAX_TITLE: usize = 120;
/// How often an agent is reminded of a promise that is late.
const REMINDER: Duration = Duration::from_secs(24 * 60 * 60);

/// Why a promise can't be made or ended.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PromiseError {
    /// The title is blank or too long.
    #[error("a promise needs a title of at most {MAX_TITLE} characters")]
    InvalidTitle,
    /// It would already be late.
    #[error("a promise can't be due in the past")]
    Past,
    /// There are already [`MAX_PROMISES`].
    #[error("there are already {MAX_PROMISES} promises")]
    TooMany,
    /// No promise has this title.
    #[error("there is no promise with this title")]
    Unknown,
}

/// Something to do for the human by a given time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Promise {
    /// Tells it from the others.
    pub title: String,
    /// When to start working on it: the agent is woken up. Never after `due`.
    pub start: SystemTime,
    /// When it must be done.
    pub due: SystemTime,
}

impl Promise {
    /// Checks a promise made at the time `now`.
    ///
    /// # Errors
    ///
    /// [`PromiseError::InvalidTitle`] or [`PromiseError::Past`].
    pub fn new(
        now: SystemTime,
        title: &str,
        start: SystemTime,
        due: SystemTime,
    ) -> Result<Self, PromiseError> {
        let title = title.trim();
        if title.is_empty() || title.chars().count() > MAX_TITLE {
            return Err(PromiseError::InvalidTitle);
        }
        if due <= now {
            return Err(PromiseError::Past);
        }
        Ok(Self {
            title: title.into(),
            start: start.min(due),
            due,
        })
    }
}

/// What happens to a promise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromiseChange {
    /// It is new, or its time changes.
    Made,
    /// It is done.
    Kept,
    /// It is given up, or no longer wanted.
    Dropped,
}

/// When an agent with these promises must look at them again, whatever else it does.
pub fn next(promises: &[Promise], now: SystemTime) -> Option<SystemTime> {
    let times = promises.iter().flat_map(|promise| {
        let reminder = (promise.due <= now).then_some(now + REMINDER);
        [Some(promise.start), Some(promise.due), reminder]
    });
    times.flatten().filter(|time| *time > now).min()
}
