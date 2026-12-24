//! What the human sees of the files of agents.

use protocol::Update;
use skills::files::{Entry, Workspace};
use skills::manage::ChangeError;
use skills::projects::{PROJECTS, RESOURCES};
use store::ProjectOverview;

use super::{Supervisor, SupervisorError};

/// Most files and folders shown at once.
const MAX_ENTRIES: usize = 1_000;

/// A folder of the workspace.
#[derive(Debug)]
pub struct FolderView {
    /// Empty for the workspace itself.
    pub path: String,
    /// The one that this folder belongs to, with the path of its own folder.
    pub project: Option<(ProjectOverview, Option<String>)>,
    /// All of them if this is the workspace itself, the latest active first.
    pub projects: Vec<(ProjectOverview, Option<String>)>,
    /// Folders first, by name.
    pub entries: Vec<Entry>,
    /// How many entries are left out.
    pub omitted: usize,
}

impl Supervisor {
    fn workspace(&self) -> Result<Workspace, ChangeError> {
        let workspace = self.factory.workspace();
        workspace.ok_or_else(|| ChangeError::Invalid("there is no workspace".into()))
    }

    /// Changes files at these paths, then tells it.
    fn change(
        &self,
        paths: &[&str],
        change: impl FnOnce(&Workspace) -> Result<(), ChangeError>,
    ) -> Result<(), SupervisorError> {
        let workspace = self.workspace()?;
        change(&workspace)?;
        for (overview, folder) in self.projects()? {
            let Some(folder) = folder else { continue };
            let given = format!("{folder}/{RESOURCES}");
            let is_in = |path: &&str| {
                let path = workspace.path(path).unwrap_or_default();
                path.strip_prefix(&given)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            };
            if paths.iter().any(is_in) {
                self.describe(&overview.project);
            }
        }
        self.publish(Update::Everything);
        Ok(())
    }

    /// Refuses the folders of projects, which follow them.
    fn check_free(&self, path: &str) -> Result<(), SupervisorError> {
        let path = self.workspace()?.path(path).map_err(ChangeError::Invalid)?;
        let is = |folder: &str| path.to_lowercase() == folder.to_lowercase();
        let mut projects = self.projects()?.into_iter();
        if is(PROJECTS) || projects.any(|(_, folder)| folder.is_some_and(|folder| is(&folder))) {
            return Err(ChangeError::Reserved.into());
        }
        Ok(())
    }

    /// Saves a file given by the human, and creates its folders. It replaces another one
    /// only if `replace`.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Change`] or [`SupervisorError::Store`].
    pub fn save_file(
        &self,
        path: &str,
        content: &[u8],
        replace: bool,
    ) -> Result<(), SupervisorError> {
        self.change(&[path], |workspace| workspace.save(path, content, replace))
    }

    /// Creates a folder, and those that lead to it.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Change`] or [`SupervisorError::Store`].
    pub fn create_folder(&self, path: &str) -> Result<(), SupervisorError> {
        self.change(&[], |workspace| workspace.create_folder(path))
    }

    /// Moves or renames a file or a folder. It never replaces anything.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Change`] or [`SupervisorError::Store`].
    pub fn move_file(&self, from: &str, to: &str) -> Result<(), SupervisorError> {
        self.check_free(from)?;
        self.change(&[from, to], |workspace| workspace.rename(from, to))
    }

    /// Deletes a file, or a folder with all it holds.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Change`] or [`SupervisorError::Store`].
    pub fn delete_file(&self, path: &str) -> Result<(), SupervisorError> {
        self.check_free(path)?;
        self.change(&[path], |workspace| workspace.delete(path))
    }

    /// Lists a folder of the workspace. The one of projects is not listed in the workspace
    /// itself, unless it holds something else than them.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownFolder`] or [`SupervisorError::Store`].
    pub fn folder(&self, path: &str) -> Result<FolderView, SupervisorError> {
        let unknown = SupervisorError::UnknownFolder;
        let workspace = self.factory.workspace();
        let workspace = workspace.ok_or_else(|| unknown("there is no workspace".into()))?;
        let path = workspace.path(path).map_err(unknown)?;
        let mut projects = self.projects()?;

        let is_project =
            |folder: &str| projects.iter().any(|(_, it)| it.as_deref() == Some(folder));
        let mut entries = match workspace.entries(&path) {
            Ok(entries) => entries,
            // It has none until it is used.
            Err(_) if is_project(&path) => Vec::new(),
            Err(error) => return Err(unknown(error)),
        };
        if path.is_empty() {
            // Those of deleted projects may be left.
            let held = workspace.entries(PROJECTS).unwrap_or_default();
            if held.iter().all(|entry| is_project(&entry.path)) {
                entries.retain(|entry| entry.path != PROJECTS);
            }
        }
        let omitted = entries.len().saturating_sub(MAX_ENTRIES);
        entries.truncate(MAX_ENTRIES);

        let owner = projects.iter().position(|(_, folder)| {
            let rest = folder
                .as_ref()
                .and_then(|folder| path.strip_prefix(folder.as_str()));
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        });
        let project = owner.map(|index| projects.swap_remove(index));
        if !path.is_empty() {
            projects.clear();
        }
        Ok(FolderView {
            path,
            project,
            projects,
            entries,
            omitted,
        })
    }
}
