//! Upgrades databases created by previous versions.
//!
//! To change the schema, add a file to `migrations/` and to [`ALL`]. Never edit
//! a published one: databases that already ran it would not get the change.
//!
//! The JSON columns hold types of the `engine` crate. Changing how these are
//! serialized needs a migration too. `tests/fixtures/` keeps a database of each
//! version to check that it can still be read: add one with each migration.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, TransactionBehavior};

use crate::StoreError;

/// Migrations in order. The version of a database is how many it went through.
pub(crate) const ALL: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_notes.sql"),
    include_str!("../migrations/0003_conversations.sql"),
    include_str!("../migrations/0004_unread.sql"),
    include_str!("../migrations/0005_unassigned.sql"),
    include_str!("../migrations/0006_instructions.sql"),
    include_str!("../migrations/0007_mission_reports.sql"),
    include_str!("../migrations/0008_spending.sql"),
    include_str!("../migrations/0009_sites.sql"),
    include_str!("../migrations/0010_plugins.sql"),
    include_str!("../migrations/0011_sprints.sql"),
    include_str!("../migrations/0012_projects.sql"),
    include_str!("../migrations/0013_accounts.sql"),
    include_str!("../migrations/0014_project_names.sql"),
    include_str!("../migrations/0015_rounds.sql"),
    include_str!("../migrations/0016_models.sql"),
    include_str!("../migrations/0017_leaves.sql"),
];

/// Runs the missing migrations: all of them, or none if one fails.
///
/// A database that is not new is first copied next to `path`.
pub(crate) fn run(
    connection: &mut Connection,
    path: &Path,
    migrations: &[&str],
) -> Result<(), StoreError> {
    let current = version(connection)?;
    check(current, migrations)?;
    if current == migrations.len() {
        return Ok(());
    }
    if current > 0 {
        back_up(connection, path, current)?;
    }

    // Lets migrations rebuild tables. It has no effect inside a transaction.
    connection.pragma_update(None, "foreign_keys", false)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Another program may have migrated it before we got the lock.
    let current = version(&transaction)?;
    check(current, migrations)?;
    for migration in &migrations[current..] {
        transaction.execute_batch(migration)?;
    }
    if transaction
        .prepare("PRAGMA foreign_key_check")?
        .exists([])?
    {
        return Err(StoreError::BrokenMigration);
    }
    transaction.pragma_update(None, "user_version", migrations.len())?;
    transaction.commit()?;
    Ok(())
}

fn version(connection: &Connection) -> Result<usize, StoreError> {
    Ok(connection.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

fn check(current: usize, migrations: &[&str]) -> Result<(), StoreError> {
    if current > migrations.len() {
        return Err(StoreError::TooRecent {
            found: current,
            supported: migrations.len(),
        });
    }
    Ok(())
}

/// Copies the database to e.g. `agents.db.v1-1766480000000.bak`.
fn back_up(connection: &Connection, path: &Path, version: usize) -> Result<(), StoreError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let mut backup = OsString::from(path);
    backup.push(format!(".v{version}-{}.bak", now.as_millis()));
    let backup = backup
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path is not valid UTF-8"))?;

    // Unlike a copy of the file, it includes what is still in the WAL.
    connection.execute("VACUUM INTO ?1", [backup])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use uuid::Uuid;

    use super::*;

    const V1: &str = "CREATE TABLE a (x INTEGER);";
    const V2: &str = "ALTER TABLE a ADD COLUMN y INTEGER NOT NULL DEFAULT 7;";

    struct Database {
        directory: PathBuf,
        connection: Connection,
    }

    impl Database {
        /// A database at version 1, with a row.
        fn new() -> Self {
            let directory = std::env::temp_dir().join(format!("store-test-{}", Uuid::new_v4()));
            fs::create_dir_all(&directory).unwrap();
            let connection = Connection::open(directory.join("test.db")).unwrap();
            let mut database = Self {
                directory,
                connection,
            };
            database.run(&[V1]).unwrap();
            database
                .connection
                .execute("INSERT INTO a VALUES (1)", [])
                .unwrap();
            database
        }

        fn run(&mut self, migrations: &[&str]) -> Result<(), StoreError> {
            run(
                &mut self.connection,
                &self.directory.join("test.db"),
                migrations,
            )
        }

        fn backups(&self) -> Vec<PathBuf> {
            fs::read_dir(&self.directory)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.extension().is_some_and(|extension| extension == "bak"))
                .collect()
        }
    }

    impl Drop for Database {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }

    #[test]
    fn new_databases_are_not_backed_up() {
        assert!(Database::new().backups().is_empty());
    }

    #[test]
    fn only_missing_migrations_run_and_data_is_kept() {
        let mut database = Database::new();
        // Running V1 again would fail: the table exists.
        database.run(&[V1, V2]).unwrap();
        database.run(&[V1, V2]).unwrap();

        assert_eq!(version(&database.connection).unwrap(), 2);
        let row: (i64, i64) = database
            .connection
            .query_row("SELECT x, y FROM a", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(row, (1, 7));
    }

    #[test]
    fn database_is_backed_up_before_migrating() {
        let mut database = Database::new();
        database.run(&[V1, V2]).unwrap();

        let backups = database.backups();
        assert_eq!(backups.len(), 1);
        let backup = Connection::open(&backups[0]).unwrap();
        assert_eq!(version(&backup).unwrap(), 1);
        let x: i64 = backup
            .query_row("SELECT * FROM a", [], |row| row.get(0))
            .unwrap();
        assert_eq!(x, 1);
    }

    #[test]
    fn failure_cancels_all_migrations() {
        let mut database = Database::new();
        assert!(database.run(&[V1, V2, "NOT SQL"]).is_err());

        assert_eq!(version(&database.connection).unwrap(), 1);
        assert!(database.connection.prepare("SELECT y FROM a").is_err());
        // Once the migration is fixed, it can run.
        database.run(&[V1, V2]).unwrap();
    }

    #[test]
    fn migration_breaking_a_reference_is_cancelled() {
        let mut database = Database::new();
        let broken = "CREATE TABLE b (id INTEGER PRIMARY KEY);
             CREATE TABLE c (b INTEGER REFERENCES b (id));
             INSERT INTO c VALUES (1);";

        assert!(matches!(
            database.run(&[V1, broken]),
            Err(StoreError::BrokenMigration)
        ));
        assert_eq!(version(&database.connection).unwrap(), 1);
    }

    #[test]
    fn databases_of_a_newer_version_are_refused() {
        let mut database = Database::new();
        database.run(&[V1, V2]).unwrap();

        assert!(matches!(
            database.run(&[V1]),
            Err(StoreError::TooRecent {
                found: 2,
                supported: 1
            })
        ));
    }
}
