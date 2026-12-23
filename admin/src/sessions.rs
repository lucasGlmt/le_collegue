//! Who is logged in.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use server::Secret;

/// How long a session lasts.
const DURATION: Duration = Duration::from_secs(12 * 3600);
/// Wrong passwords accepted during [`FAILURE_PERIOD`], against guessing.
const MAX_FAILURES: usize = 5;
const FAILURE_PERIOD: Duration = Duration::from_secs(60);

/// Why a session is not opened.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LoginError {
    WrongPassword,
    TooManyFailures,
}

/// The open sessions. They are lost when the program stops.
pub(crate) struct Sessions {
    password: Secret,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// When each session ends, by identifier.
    ends: HashMap<String, Instant>,
    failures: Vec<Instant>,
}

impl Sessions {
    pub(crate) fn new(password: Secret) -> Self {
        Self {
            password,
            state: Mutex::default(),
        }
    }

    /// Opens a session and returns its identifier, which can't be guessed.
    pub(crate) fn open(&self, password: &str, now: Instant) -> Result<String, LoginError> {
        let mut state = self.state();
        state
            .failures
            .retain(|failure| now.duration_since(*failure) < FAILURE_PERIOD);
        if state.failures.len() >= MAX_FAILURES {
            return Err(LoginError::TooManyFailures);
        }
        if !self.password.matches(password) {
            state.failures.push(now);
            return Err(LoginError::WrongPassword);
        }

        let id = random_id();
        state.ends.retain(|_, end| *end > now);
        state.ends.insert(id.clone(), now + DURATION);
        Ok(id)
    }

    pub(crate) fn is_open(&self, id: &str, now: Instant) -> bool {
        self.state().ends.get(id).is_some_and(|end| *end > now)
    }

    pub(crate) fn close(&self, id: &str) {
        self.state().ends.remove(id);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// 256 random bits, in hexadecimal.
fn random_id() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("the system provides random numbers");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "the password";

    fn sessions() -> Sessions {
        Sessions::new(Secret::new(PASSWORD, 1).unwrap())
    }

    #[test]
    fn session_lasts_until_it_ends_or_is_closed() {
        let sessions = sessions();
        let now = Instant::now();
        let first = sessions.open(PASSWORD, now).unwrap();
        let second = sessions.open(PASSWORD, now).unwrap();
        assert_ne!(first, second);
        assert!(!sessions.is_open("", now));

        sessions.close(&first);
        assert!(!sessions.is_open(&first, now));
        assert!(sessions.is_open(&second, now + DURATION - Duration::from_secs(1)));
        assert!(!sessions.is_open(&second, now + DURATION));
    }

    #[test]
    fn password_cannot_be_guessed_quickly() {
        let sessions = sessions();
        let now = Instant::now();
        for _ in 0..MAX_FAILURES {
            assert_eq!(sessions.open("wrong", now), Err(LoginError::WrongPassword));
        }
        // Even the right one, otherwise guessing could go on.
        assert_eq!(
            sessions.open(PASSWORD, now),
            Err(LoginError::TooManyFailures)
        );
        assert!(sessions.open(PASSWORD, now + FAILURE_PERIOD).is_ok());
    }
}
