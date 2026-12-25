//! Which models colleagues rely on. This only remembers it.

use std::collections::HashMap;

use rusqlite::params;
use uuid::Uuid;

use crate::{Store, StoreError};

impl Store {
    /// Changes the model that a colleague usually relies on. `None` for the one of the
    /// server.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn save_model(&mut self, colleague: Uuid, model: Option<&str>) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE colleagues SET model = ?1 WHERE id = ?2",
            params![model, colleague.to_string()],
        )?;
        Ok(())
    }

    /// The models of the colleagues who have their own.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn models(&self) -> Result<HashMap<Uuid, String>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, model FROM colleagues WHERE model IS NOT NULL")?;
        let mut rows = statement.query([])?;
        let mut models = HashMap::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            models.insert(serde_json::from_value(id.into())?, row.get(1)?);
        }
        Ok(models)
    }

    /// Changes the model of a mission or a conversation. `None` for the one of its
    /// colleague. [`save`](Self::save) does not change it.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn save_mission_model(
        &mut self,
        mission: Uuid,
        model: Option<&str>,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE missions SET model = ?1 WHERE id = ?2",
            params![model, mission.to_string()],
        )?;
        Ok(())
    }
}
