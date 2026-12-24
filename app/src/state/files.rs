use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use client::{Api, Error};
use gpui::{App, AppContext, Task};

use super::ask;

/// Copies tried before giving up, when files have the same name.
pub(super) const MAX_COPIES: usize = 1000;

/// Why a file can't be opened.
#[derive(Debug)]
pub enum FileError {
    Api(Error),
    Disk(io::Error),
}

/// Gets a file from the API and saves it among the downloads. Returns where.
pub fn download(api: &Arc<dyn Api>, path: &str, cx: &App) -> Task<Result<PathBuf, FileError>> {
    let path = path.to_owned();
    let content = ask(api, cx, {
        let path = path.clone();
        move |api| api.file(&path)
    });
    cx.background_spawn(async move {
        let content = content.await.map_err(FileError::Api)?;
        save(&downloads(), chart::file_name(&path), &content).map_err(FileError::Disk)
    })
}

#[cfg(not(test))]
fn downloads() -> PathBuf {
    dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
}

/// Tests leave the files of the human alone.
#[cfg(test)]
pub fn downloads() -> PathBuf {
    std::env::temp_dir().join(format!("app-test-{}", std::process::id()))
}

/// Saves a file without replacing another one. If it is already there, it is not copied
/// again.
fn save(folder: &Path, name: &str, content: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name = safe(name);
    for copy in 0..MAX_COPIES {
        let path = folder.join(numbered(&name, copy));
        match fs::File::create_new(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(content) {
                    // Half a file is worse than none.
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                let is_same_size =
                    fs::metadata(&path).is_ok_and(|file| file.len() == content.len() as u64);
                if is_same_size && fs::read(&path).is_ok_and(|known| known == content) {
                    return Ok(path);
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// The name of a copy of a file: the first one keeps its name.
pub(super) fn numbered(name: &str, copy: usize) -> String {
    match (copy, name.rsplit_once('.')) {
        (0, _) => name.into(),
        (_, Some((stem, extension))) if !stem.is_empty() => {
            format!("{stem} ({copy}).{extension}")
        }
        _ => format!("{name} ({copy})"),
    }
}

/// A name that all systems accept, and that stays in its folder.
pub(super) fn safe(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    // A dot would hide it, and Windows refuses them at the end.
    match name.trim().trim_matches('.').trim() {
        "" => "_".into(),
        name => name.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_never_replaces_another_one() {
        let folder = downloads().join("save");
        let _ = fs::remove_dir_all(&folder);
        let save = |content: &str| {
            let path = save(&folder, "a.b.pdf", content.as_bytes()).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), content);
            path.file_name().unwrap().to_str().unwrap().to_owned()
        };
        assert_eq!(save("one"), "a.b.pdf");
        assert_eq!(save("two"), "a.b (1).pdf");
        // Already there.
        assert_eq!(save("two"), "a.b (1).pdf");
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn names_stay_in_their_folder() {
        for (name, expected) in [
            ("..", "_"),
            ("", "_"),
            (".bashrc", "bashrc"),
            ("..\\a\n:b.pdf", "_a__b.pdf"),
            ("Été 1.pdf", "Été 1.pdf"),
        ] {
            assert_eq!(safe(name), expected);
        }
    }
}
