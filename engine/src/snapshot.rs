//! Saving an engine, to resume it after a restart.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Entry, Mission, State};

/// Everything needed to resume an [`Engine`](crate::Engine), except its brain,
/// skills and limits.
///
/// Get it with [`Engine::snapshot`](crate::Engine::snapshot) and use it with
/// [`Engine::restore`](crate::Engine::restore). It can be stored in a JSON file
/// with [`save`](Self::save), or anywhere else through [`serde`].
///
/// It contains the whole journal, skill inputs and outputs included: store it
/// as carefully as the data your skills handle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub(crate) mission: Mission,
    pub(crate) state: State,
    pub(crate) journal: Vec<Entry>,
}

impl Snapshot {
    /// Writes the snapshot to a JSON file, creating its directory if needed.
    ///
    /// An existing file is replaced at once: it is never left half-written, even
    /// if the program is killed.
    ///
    /// # Errors
    ///
    /// Any error while writing. An existing file is then left unchanged.
    pub fn save(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        let json = serde_json::to_vec_pretty(self)?;
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)?;
        }

        let mut temporary = OsString::from(path);
        temporary.push(".tmp");
        let mut file = File::create(&temporary)?;
        file.write_all(&json)?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    }

    /// Reads a snapshot written by [`save`](Self::save), or `None` if the file
    /// does not exist.
    ///
    /// # Errors
    ///
    /// Any error while reading, or if the content is invalid.
    pub fn load(path: impl AsRef<Path>) -> io::Result<Option<Self>> {
        match fs::read(path) {
            Ok(json) => Ok(Some(serde_json::from_slice(&json)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}
