//! What the human sees of the files of agents.

use skills::files::Entry;
use skills::projects::PROJECTS;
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
