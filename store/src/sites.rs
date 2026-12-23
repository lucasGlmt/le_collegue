//! The sites that agents read without asking.

use crate::{Store, StoreError};

impl Store {
    /// The trusted sites, in alphabetical order.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn sites(&self) -> Result<Vec<String>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT domain FROM sites ORDER BY domain")?;
        let sites = statement.query_map([], |row| row.get(0))?;
        Ok(sites.collect::<Result<_, _>>()?)
    }

    /// Trusts a site, if it is not already.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn save_site(&mut self, domain: &str) -> Result<(), StoreError> {
        self.connection
            .execute("INSERT OR IGNORE INTO sites VALUES (?1)", [domain])?;
        Ok(())
    }

    /// Stops trusting a site, if it was.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn delete_site(&mut self, domain: &str) -> Result<(), StoreError> {
        self.connection
            .execute("DELETE FROM sites WHERE domain = ?1", [domain])?;
        Ok(())
    }
}
