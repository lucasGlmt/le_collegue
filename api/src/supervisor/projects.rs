//! What colleagues do together.

use std::sync::{Arc, Mutex};

use engine::{Activity, OpenProject, Project};
use protocol::Update;
use store::{ProjectOverview, Store, StoreError};
use uuid::Uuid;

use super::{Supervisor, SupervisorError, lock};

/// Number of activities that an agent sees when it works on a project.
const SHOWN: usize = 60;

/// Number of activities that a review looks at.
const MAX_REVIEWED: usize = 10_000;

/// What agents need to know about projects: their list, and one of them.
pub(super) fn readers(
    store: &Arc<Mutex<Store>>,
) -> (
    impl Fn() -> Vec<Project> + Send + 'static,
    impl Fn(Uuid) -> Option<OpenProject> + Send + 'static,
) {
    let (list, open) = (Arc::clone(store), Arc::clone(store));
    (
        move || {
            let projects = logged(lock(&list).projects());
            projects.into_iter().map(|view| view.project).collect()
        },
        move |id| logged(lock(&open).open_project(id, SHOWN)),
    )
}

/// All that was done in a project, for those who review its documents.
pub(super) fn history(
    store: &Arc<Mutex<Store>>,
) -> impl Fn(Uuid) -> Vec<Activity> + Send + 'static {
    let store = Arc::clone(store);
    move |id| logged(lock(&store).project_history(id, 0, MAX_REVIEWED))
}

/// Agents can work without it.
fn logged<T: Default>(read: Result<T, StoreError>) -> T {
    read.unwrap_or_else(|error| {
        tracing::error!(%error, "can't read projects");
        T::default()
    })
}

impl Supervisor {
    /// Lists all projects, the latest active first.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::Store`].
    pub fn projects(&self) -> Result<Vec<ProjectOverview>, SupervisorError> {
        Ok(self.store().projects()?)
    }

    /// Reads a project.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownProject`] or [`SupervisorError::Store`].
    pub fn project(&self, id: Uuid) -> Result<ProjectOverview, SupervisorError> {
        let project = self.store().project(id)?;
        project.ok_or(SupervisorError::UnknownProject(id))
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

    /// Deletes a project and its history, but no file. Agents that work on it go on
    /// without it.
    ///
    /// # Errors
    ///
    /// [`SupervisorError::UnknownProject`] or [`SupervisorError::Store`].
    pub fn delete_project(&self, id: Uuid) -> Result<(), SupervisorError> {
        if !self.store().delete_project(id)? {
            return Err(SupervisorError::UnknownProject(id));
        }
        self.publish(Update::Everything);
        Ok(())
    }
}
