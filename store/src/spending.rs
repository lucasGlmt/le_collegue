use std::collections::HashMap;
use std::time::SystemTime;

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use crate::{Store, StoreError, from_nanos, to_nanos};

/// Spending is grouped by quarters of an hour: days start on one in all time
/// zones.
const PERIOD: i64 = 15 * 60 * 1_000_000_000;

/// What a request to an LLM consumed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expense {
    /// The model that answered.
    pub model: String,
    /// Tokens read, except from the cache.
    pub input: u64,
    /// Tokens read from the cache.
    pub cached_input: u64,
    /// Tokens written.
    pub output: u64,
    /// In billionths of a dollar. `None` if the price is not known.
    pub cost: Option<u64>,
}

/// What a mission consumed during a quarter of an hour, see [`Store::spending`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spending {
    /// When it starts.
    pub at: SystemTime,
    /// Who was in charge of the mission. `None` if it was deleted since.
    pub colleague: Option<Uuid>,
    /// `None` if it was deleted since.
    pub mission: Option<Uuid>,
    /// Number of requests.
    pub requests: u64,
    /// Those among them whose price was not known.
    pub unpriced: u64,
    /// In billionths of a dollar.
    pub cost: u64,
}

impl Store {
    /// Adds what a mission just consumed, on behalf of its colleague.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::TimeOutOfRange`].
    pub fn save_expense(
        &mut self,
        at: SystemTime,
        mission_id: Uuid,
        expense: &Expense,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT INTO spending
                 (at, colleague_id, mission_id, model, input, cached_input, output, cost)
             SELECT ?1, colleague_id, id, ?3, ?4, ?5, ?6, ?7 FROM missions WHERE id = ?2",
            params![
                to_nanos(at)?,
                mission_id.to_string(),
                expense.model,
                expense.input,
                expense.cached_input,
                expense.output,
                expense.cost,
            ],
        )?;
        Ok(())
    }

    /// What was consumed since then, oldest first.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn spending(&self, since: SystemTime) -> Result<Vec<Spending>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT at / ?2 * ?2 AS period, colleague_id, mission_id,
                 COUNT(*), COUNT(*) - COUNT(cost), COALESCE(SUM(cost), 0)
             FROM spending WHERE at >= ?1
             GROUP BY period, colleague_id, mission_id ORDER BY period",
        )?;
        let mut rows = statement.query([to_nanos(since)?, PERIOD])?;

        let mut spending = Vec::new();
        while let Some(row) = rows.next()? {
            spending.push(Spending {
                at: from_nanos(row.get(0)?)?,
                colleague: serde_json::from_value(row.get::<_, Option<String>>(1)?.into())?,
                mission: serde_json::from_value(row.get::<_, Option<String>>(2)?.into())?,
                requests: row.get(3)?,
                unpriced: row.get(4)?,
                cost: row.get(5)?,
            });
        }
        Ok(spending)
    }

    /// What a colleague spent since then, in billionths of a dollar.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::TimeOutOfRange`].
    pub fn spent(&self, colleague: Uuid, since: SystemTime) -> Result<u64, StoreError> {
        Ok(self.connection.query_row(
            "SELECT COALESCE(SUM(cost), 0) FROM spending WHERE colleague_id = ?1 AND at >= ?2",
            params![colleague.to_string(), to_nanos(since)?],
            |row| row.get(0),
        )?)
    }

    /// Same as [`spent`](Self::spent), for all colleagues, including the deleted ones.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::TimeOutOfRange`].
    pub fn spent_by_all(&self, since: SystemTime) -> Result<u64, StoreError> {
        Ok(self.connection.query_row(
            "SELECT COALESCE(SUM(cost), 0) FROM spending WHERE at >= ?1",
            [to_nanos(since)?],
            |row| row.get(0),
        )?)
    }

    /// Changes what a colleague can spend each month, in billionths of a dollar.
    /// `None` for no limit. This only remembers it.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn save_cap(&mut self, colleague: Uuid, cap: Option<u64>) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE colleagues SET monthly_cap = ?1 WHERE id = ?2",
            params![cap, colleague.to_string()],
        )?;
        Ok(())
    }

    /// What a colleague can spend each month, if there is a limit.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn cap(&self, colleague: Uuid) -> Result<Option<u64>, StoreError> {
        let cap = self
            .connection
            .query_row(
                "SELECT monthly_cap FROM colleagues WHERE id = ?1",
                [colleague.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(cap.flatten())
    }

    /// Same as [`cap`](Self::cap), for all those who have one.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn caps(&self) -> Result<HashMap<Uuid, u64>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, monthly_cap FROM colleagues WHERE monthly_cap IS NOT NULL")?;
        let mut rows = statement.query([])?;
        let mut caps = HashMap::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            caps.insert(serde_json::from_value(id.into())?, row.get(1)?);
        }
        Ok(caps)
    }
}
