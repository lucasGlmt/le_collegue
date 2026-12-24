//! What the human does with the files of a [`Workspace`].
//!
//! Unlike agents, the human can replace, move and delete anything, except what the server
//! writes by itself in the folder of projects.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use engine::BoxError;
use thiserror::Error;

use crate::files::{MAX_BINARY_SIZE, Workspace, readable};
use crate::projects::is_written;

/// Why the human can't change a file.
#[derive(Debug, Error)]
pub enum ChangeError {
    /// There is already a file or a folder with this name.
    #[error("there is already something with this name")]
    Taken,
    /// The server writes it by itself.
    #[error("this part of a project is written by the server")]
    Reserved,
    /// There is nothing there.
    #[error("it does not exist")]
    Unknown,
    /// The file has more than 20 MiB.
    #[error("the file is too big (more than 20 MiB)")]
    TooBig,
    /// The path can't be used, or the file system refuses.
    #[error("{0}")]
    Invalid(BoxError),
}

impl From<std::io::Error> for ChangeError {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            ErrorKind::NotFound => Self::Unknown,
            _ => Self::Invalid(error.into()),
        }
    }
}

impl Workspace {
    /// Checks where the human writes. Agents name files on a line of their own.
    fn target(&self, path: &str) -> Result<PathBuf, ChangeError> {
        if path.chars().any(|c| c.is_control() || c == '\\') {
            let error = "names can't have control characters nor \\";
            return Err(ChangeError::Invalid(error.into()));
        }
        let path = self.file(path).map_err(ChangeError::Invalid)?;
        if is_written(&path) {
            return Err(ChangeError::Reserved);
        }
        Ok(path)
    }

    /// Whether there is something with this exact name, even if the file system ignores
    /// the case.
    fn is_there(&self, path: &Path) -> bool {
        let folder = path.parent().unwrap_or(Path::new("."));
        let Ok(mut entries) = self.directory.read_dir(folder) else {
            return false;
        };
        entries.any(|entry| entry.is_ok_and(|entry| Some(&*entry.file_name()) == path.file_name()))
    }

    /// Saves a file given by the human, and creates its folders. It replaces another one
    /// only if `replace`.
    ///
    /// # Errors
    ///
    /// Any [`ChangeError`].
    pub fn save(&self, path: &str, content: &[u8], replace: bool) -> Result<(), ChangeError> {
        if content.len() as u64 > MAX_BINARY_SIZE {
            return Err(ChangeError::TooBig);
        }
        let path = self.target(path)?;
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        match self.directory.symlink_metadata(&path) {
            Ok(known) if !replace || !known.is_file() => return Err(ChangeError::Taken),
            Ok(_) => {}
            Err(_) => {
                if let Some(parent) = path.parent() {
                    self.directory.create_dir_all(parent)?;
                }
                // An agent may have made one there, since deleted.
                self.forget(&path)?;
            }
        }
        Ok(self.write(&path, content)?)
    }

    /// Creates a folder, and those that lead to it.
    ///
    /// # Errors
    ///
    /// Any [`ChangeError`].
    pub fn create_folder(&self, path: &str) -> Result<(), ChangeError> {
        let path = self.target(path)?;
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if self.directory.symlink_metadata(&path).is_ok() {
            return Err(ChangeError::Taken);
        }
        Ok(self.directory.create_dir_all(&path)?)
    }

    /// Moves or renames a file or a folder. It never replaces anything.
    ///
    /// # Errors
    ///
    /// Any [`ChangeError`].
    pub fn rename(&self, from: &str, to: &str) -> Result<(), ChangeError> {
        let (from, to) = (self.target(from)?, self.target(to)?);
        if from == to {
            return Ok(());
        }
        if to.starts_with(&from) {
            let error = "a folder can't be moved into itself";
            return Err(ChangeError::Invalid(error.into()));
        }
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        self.directory.symlink_metadata(&from)?;
        // Changing only the case is not replacing.
        let is_same = readable(&from).to_lowercase() == readable(&to).to_lowercase();
        if self.is_there(&to) || (!is_same && self.directory.symlink_metadata(&to).is_ok()) {
            return Err(ChangeError::Taken);
        }
        if let Some(parent) = to.parent() {
            self.directory.create_dir_all(parent)?;
        }
        let created = self.created().map_err(ChangeError::Invalid)?;
        self.directory.rename(&from, &self.directory, &to)?;

        let moved = created.into_iter().map(|(path, origin)| {
            let path = match path.strip_prefix(&from) {
                Ok(rest) if rest.as_os_str().is_empty() => to.clone(),
                Ok(rest) => to.join(rest),
                Err(_) => path,
            };
            (path, origin)
        });
        self.save_created(&moved.collect())
            .map_err(ChangeError::Invalid)
    }

    /// Deletes a file, or a folder with all it holds.
    ///
    /// # Errors
    ///
    /// Any [`ChangeError`].
    pub fn delete(&self, path: &str) -> Result<(), ChangeError> {
        // What the server wrote can be deleted: it is written again if needed.
        let path = self.file(path).map_err(ChangeError::Invalid)?;
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        match self.directory.symlink_metadata(&path)?.is_dir() {
            true => self.directory.remove_dir_all(&path)?,
            false => self.directory.remove_file(&path)?,
        }
        self.forget(&path)
    }

    /// Forgets which agents made what was there.
    fn forget(&self, path: &Path) -> Result<(), ChangeError> {
        let mut created = self.created().map_err(ChangeError::Invalid)?;
        let known = created.len();
        created.retain(|made, _| !made.starts_with(path));
        match created.len() == known {
            true => Ok(()),
            false => self.save_created(&created).map_err(ChangeError::Invalid),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use uuid::Uuid;

    use super::*;

    #[test]
    fn the_human_manages_files() {
        let root = std::env::temp_dir().join(format!("skills-test-{}", Uuid::new_v4()));
        let workspace = Workspace::open(&root).unwrap();
        let ada = Uuid::from_u128(1);
        let mut skills = workspace.skills(ada);
        let mut run = |name: &str, input: &str| {
            let skill = skills.iter_mut().find(|skill| skill.name() == name);
            skill.unwrap().run(input).map_err(|error| error.to_string())
        };
        let read = |path: &str| fs::read_to_string(root.join(path)).unwrap();

        workspace.save("a/b.md", b"one", false).unwrap();
        let taken = workspace.save("a/b.md", b"two", false);
        assert!(matches!(taken, Err(ChangeError::Taken)));
        assert_eq!(read("a/b.md"), "one");
        workspace.save("a/b.md", b"two", true).unwrap();
        assert_eq!(read("a/b.md"), "two");
        assert!(matches!(
            workspace.save("a", b"", true),
            Err(ChangeError::Taken)
        ));
        for path in ["", "../a", ".env", "a/.env", "a\nb", "a\\b", "/a"] {
            let refused = workspace.save(path, b"", true);
            assert!(matches!(refused, Err(ChangeError::Invalid(_))), "{path:?}");
        }
        let big = vec![0; MAX_BINARY_SIZE as usize + 1];
        let refused = workspace.save("big", &big, false);
        assert!(matches!(refused, Err(ChangeError::TooBig)));

        workspace.create_folder("c/d").unwrap();
        let taken = workspace.create_folder("a/b.md");
        assert!(matches!(taken, Err(ChangeError::Taken)));

        // Its author can still change a file that was moved, not one that the human wrote.
        run("create_file", "a/made.md\nmine").unwrap();
        workspace.rename("a", "c/e").unwrap();
        run("replace_own_file", "c/e/made.md\nstill mine").unwrap();
        assert!(!root.join("a").exists());
        workspace.delete("c/e/made.md").unwrap();
        workspace.save("c/e/made.md", b"human", false).unwrap();
        assert!(run("replace_own_file", "c/e/made.md\nno").is_err());

        let taken = workspace.rename("c/e/made.md", "c/e/b.md");
        assert!(matches!(taken, Err(ChangeError::Taken)));
        workspace.rename("c/e/b.md", "c/e/B.md").unwrap();
        assert!(workspace.is_there(Path::new("c/e/B.md")));
        assert!(!workspace.is_there(Path::new("c/e/b.md")));
        assert!(matches!(
            workspace.rename("c", "c/f"),
            Err(ChangeError::Invalid(_))
        ));
        assert!(matches!(
            workspace.rename("lost", "g"),
            Err(ChangeError::Unknown)
        ));
        workspace.delete("c").unwrap();
        assert!(matches!(workspace.delete("c"), Err(ChangeError::Unknown)));

        // A longer one would block everyone else.
        let deep = |depth| vec!["a"; depth].join("/");
        workspace.save(&deep(32), b"", false).unwrap();
        let refused = workspace.save(&deep(33), b"", false);
        assert!(matches!(refused, Err(ChangeError::Invalid(_))));
        for path in ["projets", "Projets/"] {
            let refused = workspace.save(path, b"", false);
            assert!(matches!(refused, Err(ChangeError::Reserved)), "{path}");
        }

        // The server writes this. The rest of a project is open to the human.
        for path in ["projets/x/projet.md", "projets/x/sources/a.csv"] {
            let refused = workspace.save(path, b"", true);
            assert!(matches!(refused, Err(ChangeError::Reserved)));
        }
        let given = "projets/x/ressources/charte.md";
        workspace.save(given, b"Blue", false).unwrap();
        let error = run("replace_file", &format!("{given}\nRed")).unwrap_err();
        assert!(error.contains("human"), "{error}");
        assert_eq!(run("read_file", given).unwrap(), "Blue");
        assert_eq!(workspace.resources("projets/x"), [given]);
        assert!(workspace.resources("projets/y").is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
