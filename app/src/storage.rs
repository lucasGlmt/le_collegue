//! What the app keeps on this computer, except secrets.

use std::io;
use std::path::{Path, PathBuf};

/// Where a file is kept, if this system has a place for it.
pub fn file(name: &str) -> Option<PathBuf> {
    // As for the keychain, development has its own.
    let folder = if cfg!(debug_assertions) {
        "le-collegue-dev"
    } else {
        "le-collegue"
    };
    Some(dirs::config_dir()?.join(folder).join(name))
}

/// Replaces a file at once: it is never half written.
///
/// # Errors
///
/// Any error from the file system.
pub fn write(file: &Path, content: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut new = file.to_owned();
    new.as_mut_os_string().push(".new");
    std::fs::write(&new, content)?;
    std::fs::rename(new, file)
}
