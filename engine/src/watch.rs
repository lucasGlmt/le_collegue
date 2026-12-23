//! What happens outside, that an agent can react to.

use crate::BoxError;

/// Looks for something new outside, such as a mail, on behalf of all agents. Those that
/// [follow](crate::Decision::Follow) it are woken up: they need not look by themselves.
pub trait Watch: Send + Sync {
    /// Unique name of the signal, used by the brain to follow it.
    fn name(&self) -> &str;

    /// What the signal tells and when, written for the brain.
    fn description(&self) -> &str;

    /// Finds what happened since the last time. `since` is the position returned
    /// then, `None` the first time.
    ///
    /// # Errors
    ///
    /// Any failure. This is tried again later, from the same position.
    fn look(&self, since: Option<&str>) -> Result<News, BoxError>;
}

/// What a [`Watch`] finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct News {
    /// Where to look from next time.
    pub position: String,
    /// What happened, for the brain. `None` if nothing did.
    pub text: Option<String>,
}

/// A signal that can be followed, as shown to the brain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignalInfo {
    /// See [`Watch::name`].
    pub name: String,
    /// See [`Watch::description`].
    pub description: String,
}
