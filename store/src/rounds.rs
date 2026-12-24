use std::collections::HashMap;

use rusqlite::params;
use uuid::Uuid;

use crate::{Store, StoreError};

/// When a colleague looks by itself at what could help the human.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Round {
    /// In minutes since midnight.
    pub at: u16,
    /// The day of the last one, as given to [`Store::save_round`] or
    /// [`Store::round_done`].
    pub last: Option<String>,
}

impl Store {
    /// Changes when a colleague makes its daily round, or stops them if `at` is `None`.
    /// The next one is after the day `last`, if any.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn save_round(
        &mut self,
        colleague: Uuid,
        at: Option<u16>,
        last: Option<&str>,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE colleagues SET round_at = ?1, round_on = ?2 WHERE id = ?3",
            params![at, last, colleague.to_string()],
        )?;
        Ok(())
    }

    /// Remembers the day of the last round of a colleague.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn round_done(&mut self, colleague: Uuid, day: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE colleagues SET round_on = ?1 WHERE id = ?2",
            params![day, colleague.to_string()],
        )?;
        Ok(())
    }

    /// The rounds of the colleagues who make some.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn rounds(&self) -> Result<HashMap<Uuid, Round>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, round_at, round_on FROM colleagues WHERE round_at IS NOT NULL")?;
        let mut rows = statement.query([])?;
        let mut rounds = HashMap::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let round = Round {
                at: row.get(1)?,
                last: row.get(2)?,
            };
            rounds.insert(serde_json::from_value(id.into())?, round);
        }
        Ok(rounds)
    }
}
