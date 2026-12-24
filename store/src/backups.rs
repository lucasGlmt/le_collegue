//! Copies of the database, to come back to if it is damaged or lost by mistake.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::StoreError;

/// Directory of the copies, next to the database.
const DIRECTORY: &str = "backups";
/// How many are kept.
const MAX: usize = 14;

/// Copies a database once a day into `backups/`, next to it, and forgets the oldest copies.
/// It can be used meanwhile. `day` is such as 2026-12-24. Returns the copy, or `None` if there
/// is already one for this day.
///
/// # Errors
///
/// Any error from SQLite or the file system. Previous copies are then all kept.
pub fn back_up(database: &Path, day: &str) -> Result<Option<PathBuf>, StoreError> {
    let name = database.file_stem().unwrap_or_default().to_string_lossy();
    let prefix = format!("{name}-");
    let directory = database.with_file_name(DIRECTORY);
    let backup = directory.join(format!("{prefix}{day}.db"));
    if backup.exists() {
        return Ok(None);
    }

    fs::create_dir_all(&directory)?;
    // Under another name until it is complete.
    let draft = directory.join(format!(".{prefix}{day}.tmp"));
    copy(database, &draft).inspect_err(|_| {
        let _ = fs::remove_file(&draft);
    })?;
    fs::rename(&draft, &backup)?;
    forget(&directory, &prefix)?;
    Ok(Some(backup))
}

fn copy(database: &Path, copy: &Path) -> Result<(), StoreError> {
    let path = copy
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path is not valid UTF-8"))?;
    // Empty, which SQLite accepts. It also replaces what an interrupted copy left.
    let file = File::create(copy)?;
    // It holds the same secrets as the database.
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;

    let connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    connection.busy_timeout(std::time::Duration::from_secs(10))?;
    // Unlike a copy of the file, it includes what is still in the WAL.
    connection.execute("VACUUM INTO ?1", [path])?;
    // A copy that can't be read would only be noticed too late.
    let made = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let state: String = made.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if state != "ok" {
        return Err(io::Error::other(format!("the copy is damaged: {state}")).into());
    }
    file.sync_all()?;
    Ok(())
}

/// Deletes the oldest copies. Other files are left alone.
fn forget(directory: &Path, prefix: &str) -> io::Result<()> {
    let mut backups = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let day = name
            .strip_prefix(prefix)
            .and_then(|n| n.strip_suffix(".db"));
        if day.is_some_and(is_day) {
            backups.push(entry.path());
        }
    }
    // By day, as only this changes in their names.
    backups.sort();
    let old = backups.len().saturating_sub(MAX);
    backups[..old].iter().try_for_each(fs::remove_file)
}

fn is_day(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(index, byte)| match index {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

#[cfg(test)]
mod tests {
    use engine::Colleague;
    use uuid::Uuid;

    use super::*;
    use crate::Store;

    #[test]
    fn there_is_a_copy_for_each_of_the_last_days() {
        let directory = std::env::temp_dir().join(format!("store-test-{}", Uuid::new_v4()));
        let database = directory.join("api.db");
        // Stays open, as when the server runs.
        let mut store = Store::open(&database).unwrap();
        store
            .save_colleague(&Colleague::new("Ada").unwrap())
            .unwrap();

        let first = back_up(&database, "2026-11-01").unwrap().unwrap();
        assert_eq!(first, directory.join("backups/api-2026-11-01.db"));
        assert!(back_up(&database, "2026-11-01").unwrap().is_none());
        store
            .save_colleague(&Colleague::new("Bob").unwrap())
            .unwrap();
        // An interrupted one does not matter.
        fs::write(directory.join("backups/.api-2026-11-02.tmp"), "x").unwrap();
        fs::write(directory.join("backups/api-mine.db"), "x").unwrap();
        let second = back_up(&database, "2026-11-02").unwrap().unwrap();
        let known = |path: &Path| Store::open(path).unwrap().colleagues().unwrap().len();
        assert_eq!((known(&first), known(&second)), (1, 2));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&second).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        for day in 3..=16 {
            back_up(&database, &format!("2026-11-{day:02}")).unwrap();
        }
        assert!(!first.exists() && !second.exists());
        assert!(directory.join("backups/api-2026-11-03.db").exists());
        assert!(directory.join("backups/api-mine.db").exists());
        assert!(back_up(&directory.join("missing.db"), "2026-11-20").is_err());
        fs::remove_dir_all(directory).unwrap();
    }
}
