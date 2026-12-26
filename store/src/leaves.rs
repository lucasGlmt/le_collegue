use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use crate::{Store, StoreError};

/// A time during which a colleague does nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leave {
    /// The day it is back, such as `2027-01-04`. `None` until the human says so.
    pub back: Option<String>,
}

impl Store {
    /// Puts a colleague on leave, or ends its leave if `leave` is `None`.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn save_leave(&mut self, colleague: Uuid, leave: Option<&Leave>) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE colleagues SET is_away = ?1, back_on = ?2 WHERE id = ?3",
            params![
                leave.is_some(),
                leave.and_then(|leave| leave.back.as_deref()),
                colleague.to_string()
            ],
        )?;
        Ok(())
    }

    /// The leave of a colleague, if it is on leave.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn leave(&self, colleague: Uuid) -> Result<Option<Leave>, StoreError> {
        let leave = self.connection.query_row(
            "SELECT back_on FROM colleagues WHERE id = ?1 AND is_away",
            [colleague.to_string()],
            |row| Ok(Leave { back: row.get(0)? }),
        );
        Ok(leave.optional()?)
    }

    /// Same as [`leave`](Self::leave), for all those who are on leave.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn leaves(&self) -> Result<HashMap<Uuid, Leave>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, back_on FROM colleagues WHERE is_away")?;
        let mut rows = statement.query([])?;
        let mut leaves = HashMap::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let leave = Leave { back: row.get(1)? };
            leaves.insert(serde_json::from_value(id.into())?, leave);
        }
        Ok(leaves)
    }
}
