//! The accounts of plugins: their settings, and what is kept for them.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use uuid::Uuid;

use crate::{Store, StoreError};

/// A plugin linked to a service. A plugin may have several ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// Identifies it among those of all plugins.
    pub id: String,
    /// The one that it uses.
    pub plugin: String,
    /// Tells it from the other ones of the plugin. Empty if it does not need to be.
    pub name: String,
    /// The only colleagues that can use it, `None` for all of them.
    pub access: Option<Vec<Uuid>>,
}

impl Store {
    /// All accounts, oldest first.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or invalid data.
    pub fn accounts(&self) -> Result<Vec<Account>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, plugin, name, is_open FROM accounts ORDER BY rowid")?;
        let mut allowed = self
            .connection
            .prepare("SELECT colleague_id FROM account_colleagues WHERE account = ?1")?;
        let mut rows = statement.query([])?;
        let mut accounts = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let access = if row.get(3)? {
                None
            } else {
                let ids = allowed.query_map([&id], |row| row.get::<_, String>(0))?;
                let ids: Vec<_> = ids
                    .map(|id| id.map(Value::from))
                    .collect::<Result<_, _>>()?;
                Some(serde_json::from_value(ids.into())?)
            };
            accounts.push(Account {
                id,
                plugin: row.get(1)?,
                name: row.get(2)?,
                access,
            });
        }
        Ok(accounts)
    }

    /// Adds an account, or replaces its name and who can use it. With `settings`, these are replaced
    /// too, and what was kept for it is forgotten.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, such as an unknown colleague. Nothing is then changed.
    pub fn save_account(
        &mut self,
        account: &Account,
        settings: Option<&BTreeMap<String, String>>,
    ) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO accounts VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, is_open = excluded.is_open",
            params![
                account.id,
                account.plugin,
                account.name,
                account.access.is_none()
            ],
        )?;
        transaction.execute(
            "DELETE FROM account_colleagues WHERE account = ?1",
            [&account.id],
        )?;
        for colleague in account.access.iter().flatten() {
            transaction.execute(
                "INSERT OR IGNORE INTO account_colleagues VALUES (?1, ?2)",
                params![account.id, colleague.to_string()],
            )?;
        }
        if let Some(settings) = settings {
            transaction.execute(
                "DELETE FROM plugin_values WHERE account = ?1",
                [&account.id],
            )?;
            for (key, value) in settings {
                transaction.execute(
                    "INSERT INTO plugin_values VALUES (?1, 'setting', ?2, ?3)",
                    params![account.id, key, value],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Deletes an account and all that was kept for it.
    ///
    /// # Errors
    ///
    /// Any error from SQLite. Nothing is then changed.
    pub fn delete_account(&mut self, id: &str) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM plugin_values WHERE account = ?1", [id])?;
        transaction.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
        transaction.commit()?;
        Ok(())
    }

    /// The settings of an account. Empty if there is no such account.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn account_settings(&self, id: &str) -> Result<BTreeMap<String, String>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT key, value FROM plugin_values WHERE account = ?1 AND kind = 'setting'",
        )?;
        let settings = statement.query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(settings.collect::<Result<_, _>>()?)
    }

    /// Something that is kept for an account.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn plugin_state(&self, account: &str, key: &str) -> Result<Option<String>, StoreError> {
        let value = self
            .connection
            .query_row(
                "SELECT value FROM plugin_values
                 WHERE account = ?1 AND kind = 'state' AND key = ?2",
                [account, key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value)
    }

    /// Keeps something for an account.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn save_plugin_state(
        &mut self,
        account: &str,
        key: &str,
        value: &str,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT OR REPLACE INTO plugin_values VALUES (?1, 'state', ?2, ?3)",
            params![account, key, value],
        )?;
        Ok(())
    }
}
