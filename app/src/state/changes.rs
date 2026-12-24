//! What the human changes in the workspace.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use client::{Api, Error};
use gpui::{App, AppContext, Task};
use protocol::MAX_FILE;
use uuid::Uuid;

use super::{FileError, ask};

/// A change of the workspace. Paths are relative to it.
#[derive(Debug, Clone)]
pub enum FileChange {
    CreateProject {
        name: String,
    },
    RenameProject {
        id: Uuid,
        name: String,
    },
    /// With its folder.
    DeleteProject {
        id: Uuid,
    },
    CreateFolder {
        path: String,
    },
    Move {
        from: String,
        to: String,
    },
    Delete {
        path: String,
    },
    Write {
        path: String,
        text: String,
        /// What was there, or `None` for a new file.
        known: Option<String>,
    },
}

fn refused(code: &str) -> Error {
    Error::Refused {
        code: code.into(),
        message: code.replace('_', " "),
    }
}

/// Makes a change. Returns the folder to look at if it is another one.
pub fn change(
    api: &Arc<dyn Api>,
    change: FileChange,
    cx: &App,
) -> Task<Result<Option<String>, Error>> {
    ask(api, cx, move |api| {
        match change {
            FileChange::CreateProject { name } => return Ok(api.create_project(&name)?.folder),
            FileChange::RenameProject { id, name } => api.rename_project(id, &name).map(drop)?,
            FileChange::DeleteProject { id } => api.delete_project(id, true)?,
            FileChange::CreateFolder { path } => api.create_folder(&path)?,
            FileChange::Move { from, to } => api.move_file(&from, &to)?,
            FileChange::Delete { path } => api.delete_file(&path)?,
            FileChange::Write { path, text, known } => {
                // A colleague may have changed it since it was opened.
                if let Some(known) = &known
                    && api.file(&path)? != known.as_bytes()
                {
                    return Err(refused("file_changed"));
                }
                api.save_file(&path, text.as_bytes(), known.is_some())?;
            }
        }
        Ok(None)
    })
}

/// Reads a text of the workspace, to change it.
pub fn read_text(api: &Arc<dyn Api>, path: &str, cx: &App) -> Task<Result<String, Error>> {
    let path = path.to_owned();
    ask(api, cx, move |api| {
        String::from_utf8(api.file(&path)?).map_err(|_| refused("not_a_text"))
    })
}

/// What became of files sent to the workspace.
#[derive(Debug, Default)]
pub struct Sent {
    pub saved: usize,
    /// Those whose name is already used.
    pub taken: Vec<PathBuf>,
    /// The names of the others, with what happened.
    pub failed: Vec<(String, FileError)>,
}

/// The name of a file of this computer.
pub fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Sends files of this computer to a folder, one after the other. They replace those of the
/// same name only if `replace`.
pub fn send(
    api: &Arc<dyn Api>,
    files: Vec<PathBuf>,
    folder: String,
    replace: bool,
    cx: &App,
) -> Task<Sent> {
    let api = Arc::clone(api);
    cx.background_spawn(async move {
        let mut sent = Sent::default();
        for file in files {
            let name = name_of(&file);
            match send_one(&*api, &file, &join(&folder, &name), replace) {
                Ok(()) => sent.saved += 1,
                Err(FileError::Api(Error::Refused { code, .. })) if code == "file_exists" => {
                    sent.taken.push(file);
                }
                Err(error) => sent.failed.push((name, error)),
            }
        }
        sent
    })
}

fn send_one(api: &dyn Api, file: &Path, path: &str, replace: bool) -> Result<(), FileError> {
    // Before reading it.
    let size = fs::metadata(file).map_err(FileError::Disk)?.len();
    if size > MAX_FILE as u64 {
        return Err(FileError::Api(refused("file_too_big")));
    }
    let content = fs::read(file).map_err(FileError::Disk)?;
    api.save_file(path, &content, replace)
        .map_err(FileError::Api)
}

/// The path of what has this name in a folder.
pub fn join(folder: &str, name: &str) -> String {
    match folder {
        "" => name.into(),
        folder => format!("{folder}/{name}"),
    }
}
