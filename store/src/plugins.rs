//! The settings of plugins, and what they keep.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension, params};

use crate::{Store, StoreError};

impl Store {
    /// The settings of a plugin. Empty if it is not used.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn plugin_settings(&self, plugin: &str) -> Result<BTreeMap<String, String>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT key, value FROM plugin_values WHERE plugin = ?1 AND kind = 'setting'",
        )?;
        let settings = statement.query_map([plugin], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(settings.collect::<Result<_, _>>()?)
    }

    /// Replaces the settings of a plugin, and forgets what it kept. Without any,
    /// nothing is left of it.
    ///
    /// # Errors
    ///
    /// Any error from SQLite. Nothing is then changed.
    pub fn save_plugin_settings(
        &mut self,
        plugin: &str,
        settings: &BTreeMap<String, String>,
    ) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM plugin_values WHERE plugin = ?1", [plugin])?;
        for (key, value) in settings {
            transaction.execute(
                "INSERT INTO plugin_values VALUES (?1, 'setting', ?2, ?3)",
                params![plugin, key, value],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Something that a plugin keeps.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn plugin_state(&self, plugin: &str, key: &str) -> Result<Option<String>, StoreError> {
        let value = self
            .connection
            .query_row(
                "SELECT value FROM plugin_values
                 WHERE plugin = ?1 AND kind = 'state' AND key = ?2",
                [plugin, key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value)
    }

    /// Keeps something for a plugin.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn save_plugin_state(
        &mut self,
        plugin: &str,
        key: &str,
        value: &str,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT OR REPLACE INTO plugin_values VALUES (?1, 'state', ?2, ?3)",
            params![plugin, key, value],
        )?;
        Ok(())
    }
}
