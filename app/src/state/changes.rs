//! What the human changes in the workspace.

use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use client::{Api, Error};
use gpui::{App, AppContext, Image, ImageFormat, Task};
use protocol::MAX_FILE;
use uuid::Uuid;

use super::files::{MAX_COPIES, numbered, safe};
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
            // Its folder follows its name until something is put there.
            FileChange::RenameProject { id, name } => {
                return Ok(api.rename_project(id, &name)?.folder);
            }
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

/// Whether the human can change this file: the server writes some of those of projects.
pub fn is_editable(path: &str) -> bool {
    let names: Vec<_> = path.split('/').collect();
    !matches!(
        names[..],
        ["projets", _, "projet.md"] | ["projets", _, "sources", ..]
    )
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
    let content = read(file)?;
    api.save_file(path, &content, replace)
        .map_err(FileError::Api)
}

fn read(file: &Path) -> Result<Vec<u8>, FileError> {
    // Before reading it.
    let size = fs::metadata(file).map_err(FileError::Disk)?.len();
    if size > MAX_FILE as u64 {
        return Err(FileError::Api(refused("file_too_big")));
    }
    fs::read(file).map_err(FileError::Disk)
}

/// Where the files given in messages are kept.
const ATTACHMENTS: &str = "pieces-jointes";

/// What goes with a message.
#[derive(Debug, Clone)]
pub enum Attached {
    /// A file of this computer.
    File(PathBuf),
    /// An image that was copied, with its name.
    Image(String, Arc<Image>),
}

/// Copied images have none. Those that colleagues can't look at will become PNG ones.
pub fn image_extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Svg => "svg",
        _ => "png",
    }
}

/// The content of an image, as its [extension](image_extension) says.
fn converted(image: &Image) -> Result<Vec<u8>, FileError> {
    if matches!(
        image.format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Svg
    ) {
        return Ok(image.bytes.clone());
    }
    let mut png = Cursor::new(Vec::new());
    image::load_from_memory(&image.bytes)
        .and_then(|image| image.write_to(&mut png, image::ImageFormat::Png))
        .map_err(|error| FileError::Disk(io::Error::other(error)))?;
    Ok(png.into_inner())
}

/// Sends what goes with a message. Returns its path in the workspace, where it never replaces
/// another file.
pub fn attach(api: &Arc<dyn Api>, it: Attached, cx: &App) -> Task<Result<String, FileError>> {
    let api = Arc::clone(api);
    cx.background_spawn(async move {
        match it {
            Attached::File(file) => attach_one(&*api, &name_of(&file), &read(&file)?),
            Attached::Image(name, image) => attach_one(&*api, &name, &converted(&image)?),
        }
    })
}

fn attach_one(api: &dyn Api, name: &str, content: &[u8]) -> Result<String, FileError> {
    if content.len() > MAX_FILE {
        return Err(FileError::Api(refused("file_too_big")));
    }
    // It would end the block that holds the path in the message.
    let name = safe(name).replace('`', "_");
    for copy in 0..MAX_COPIES {
        let path = join(ATTACHMENTS, &numbered(&name, copy));
        match api.save_file(&path, content, false) {
            Ok(()) => return Ok(path),
            Err(Error::Refused { code, .. }) if code == "file_exists" => {
                // Given again.
                if api.file(&path).is_ok_and(|known| known == content) {
                    return Ok(path);
                }
            }
            Err(error) => return Err(FileError::Api(error)),
        }
    }
    Err(FileError::Api(refused("file_exists")))
}

/// The path of what has this name in a folder.
pub fn join(folder: &str, name: &str) -> String {
    match folder {
        "" => name.into(),
        folder => format!("{folder}/{name}"),
    }
}
