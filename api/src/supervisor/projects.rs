//! What colleagues do together.

use std::fmt::Write;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use engine::project::Action;
use engine::{Activity, BoxError, Engine, Entry, Event};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::Update;
use skills::files::Workspace;
use skills::projects::folder;
use store::{ProjectOverview, Store, StoreError};
use uuid::Uuid;

use super::{Supervisor, SupervisorError, lock};

/// Number of activities that an agent sees when it works on a project.
const SHOWN: usize = 60;

/// Number of activities that a review and the folder of a project look at.
const MAX_READ: usize = 10_000;

/// The skills whose inputs are the sources of a project.
const READ_FILE: &str = "read_file";
const READ_WEB_PAGE: &str = "read_web_page";

const NO_WORKSPACE: &str = "there is no workspace";

/// Agents can work without it.
fn logged<T: Default>(read: Result<T, StoreError>) -> T {
    read.unwrap_or_else(|error| {
        tracing::error!(%error, "can't read projects");
        T::default()
    })
}

/// Keeps in the folder of a project what was just read for it, and tells there what it is
/// about. Agents work without it: failures are only logged.
pub(super) fn fill_folder(
    store: &Mutex<Store>,
    workspace: &Workspace,
    project: Uuid,
    new: &[Entry],
) {
    let is_told = |entry: &Entry| {
        matches!(
            entry.event,
            Event::ProjectOpened { .. }
                | Event::ProjectNoted { .. }
                | Event::HumanSaid { .. }
                | Event::HumanAnswered { .. }
                | Event::Requested { .. }
                | Event::Redefined { .. }
                | Event::SkillSucceeded { .. }
        )
    };
    if !new.iter().any(is_told) {
        return;
    }
    let Some(overview) = logged(lock(store).project(project)) else {
        return;
    };
    let path = folder(&overview.project);
    let warn = |error: BoxError| tracing::warn!(%error, folder = path, "can't fill the folder");
    for entry in new {
        if let Event::SkillSucceeded { skill, input, .. } = &entry.event
            && skill == READ_FILE
        {
            workspace.keep_source(&path, input).unwrap_or_else(warn);
        }
    }
    let history = logged(lock(store).project_history(project, 0, MAX_READ));
    let sheet = sheet(
        &overview.project.name,
        &history,
        &workspace.deliverables(&path),
    );
    workspace.write_sheet(&path, &sheet).unwrap_or_else(warn);
}

/// What a project is about, for the human as well as for agents. Their notes are left out:
/// a reviewer, which may read this, must not know them.
fn sheet(name: &str, history: &[Activity], deliverables: &[String]) -> String {
    let mut sources: Vec<&str> = Vec::new();
    let mut requests = String::new();
    for activity in history {
        let at = day(activity.at);
        // Nothing can fail when writing to a string.
        let _ = match &activity.action {
            Action::Requested { text } => write!(requests, "\n{at} :\n\n{}\n", quoted(text)),
            Action::Answered { question, answer } => {
                write!(
                    requests,
                    "\n{at}, à la question « {question} » :\n\n{}\n",
                    quoted(answer)
                )
            }
            Action::Used { skill, input } if skill == READ_FILE || skill == READ_WEB_PAGE => {
                let input = input.strip_suffix(" …").unwrap_or(input).trim();
                if !sources.contains(&input) {
                    sources.push(input);
                }
                Ok(())
            }
            _ => Ok(()),
        };
    }
    let list =
        |items: &[&str]| -> String { items.iter().map(|item| format!("- {item}\n")).collect() };
    let deliverables: Vec<_> = deliverables.iter().map(String::as_str).collect();
    let mut sheet = format!("# {name}\n");
    for (title, content) in [
        ("Demandes", requests.trim_start().to_owned()),
        ("Sources", list(&sources)),
        ("Livrables", list(&deliverables)),
    ] {
        if !content.is_empty() {
            let _ = write!(sheet, "\n## {title}\n\n{content}");
        }
    }
    sheet
}

fn day(time: SystemTime) -> String {
    let time = Timestamp::try_from(time).unwrap_or_default();
    let time = time.to_zoned_datetime(TimeZone::system());
    time.strftime("%d/%m/%Y").to_string()
}

fn quoted(text: &str) -> String {
    let lines: Vec<_> = text.lines().map(|line| format!("> {line}")).collect();
    lines.join("\n")
}

impl Supervisor {
    /// Lets an agent work on projects, and have its documents reviewed.
    pub(super) fn with_projects(&self, engine: Engine) -> Engine {
        let store = || Arc::clone(&self.store);
        let (list, open, reviewed, read) = (store(), store(), store(), store());
        let find = store();
        let (shown, sources) = (self.factory.workspace(), self.factory.workspace());
        let has_folder = shown.is_some();
        engine
            .with_projects(
                move || {
                    let projects = logged(lock(&list).projects());
                    projects.into_iter().map(|view| view.project).collect()
                },
                move |id| {
                    let mut project = logged(lock(&open).open_project(id, SHOWN))?;
                    project.folder = has_folder.then(|| folder(&project.project));
                    Some(project)
                },
                move |name| Ok(lock(&find).find_or_create_project(name, SystemTime::now())?),
            )
            .with_reviews(
                move |id| logged(lock(&reviewed).project_history(id, 0, MAX_READ)),
                move |path| shown.as_ref().ok_or(NO_WORKSPACE)?.document(path),
                move |id, path| {
                    let project = logged(lock(&read).project(id)).ok_or("unknown project")?;
                    let workspace = sources.as_ref().ok_or(NO_WORKSPACE)?;
                    workspace.source(&folder(&project.project), path)
                },
            )
    }

    /// Lists all projects with the path of their folder, the latest active first.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Store`].
    pub fn projects(&self) -> Result<Vec<(ProjectOverview, Option<String>)>, SupervisorError> {
        let projects = self.store().projects()?;
        Ok(projects.into_iter().map(|p| self.with_folder(p)).collect())
    }

    /// Reads a project, with the path of its folder.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownProject`] or [`SupervisorError::Store`].
    pub fn project(&self, id: Uuid) -> Result<(ProjectOverview, Option<String>), SupervisorError> {
        let project = self.store().project(id)?;
        let project = project.ok_or(SupervisorError::UnknownProject(id))?;
        Ok(self.with_folder(project))
    }

    fn with_folder(&self, overview: ProjectOverview) -> (ProjectOverview, Option<String>) {
        let folder = self.factory.workspace().map(|_| folder(&overview.project));
        (overview, folder)
    }

    /// Reads who did what in a project: at most `limit` activities from the position
    /// `from`, oldest first.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownProject`] or [`SupervisorError::Store`].
    pub fn project_history(
        &self,
        id: Uuid,
        from: usize,
        limit: usize,
    ) -> Result<Vec<Activity>, SupervisorError> {
        self.project(id)?;
        Ok(self.store().project_history(id, from, limit)?)
    }

    /// Deletes a project and its history, and its folder if `with_files`. Agents that
    /// work on it go on without it.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownProject`], [`SupervisorError::Folder`] or
    /// [`SupervisorError::Store`].
    pub fn delete_project(&self, id: Uuid, with_files: bool) -> Result<(), SupervisorError> {
        let (overview, _) = self.project(id)?;
        let delete_files = || match self.factory.workspace().filter(|_| with_files) {
            Some(workspace) => workspace
                .delete_folder(&overview.project)
                .map_err(SupervisorError::Folder),
            None => Ok(()),
        };
        // First, to be able to try again if it fails.
        delete_files()?;
        if !self.store().delete_project(id)? {
            return Err(SupervisorError::UnknownProject(id));
        }
        // An agent may have added something meanwhile.
        delete_files()?;
        self.publish(Update::Everything);
        Ok(())
    }
}
