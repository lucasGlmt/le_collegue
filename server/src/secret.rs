use std::fmt;

use subtle::ConstantTimeEq;
use thiserror::Error;

/// A secret too short to be safe.
#[derive(Debug, Error)]
#[error("it must have at least {0} characters")]
pub struct SecretError(usize);

/// A password or a token. It is never displayed.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    /// Wraps a secret, which must have at least `min` characters.
    ///
    /// # Errors
    ///
    /// [`SecretError`] if it is shorter.
    pub fn new(secret: &str, min: usize) -> Result<Self, SecretError> {
        if secret.chars().count() < min {
            return Err(SecretError(min));
        }
        Ok(Self(secret.into()))
    }

    /// Whether `other` is this secret. The time it takes does not tell which
    /// part is wrong.
    pub fn matches(&self, other: &str) -> bool {
        self.0.as_bytes().ct_eq(other.as_bytes()).into()
    }

    /// The secret itself, to send it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(…)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_is_compared_but_never_displayed() {
        let secret = Secret::new("tâche", 5).unwrap();
        assert!(secret.matches("tâche"));
        for other in ["", "tâch", "tâches", "TÂCHE"] {
            assert!(!secret.matches(other), "{other}");
        }
        assert!(!format!("{secret:?}").contains("tâche"));
    }

    #[test]
    fn short_secrets_are_refused() {
        assert!(Secret::new("", 1).is_err());
        assert!(Secret::new("tâche", 6).is_err());
    }
}
