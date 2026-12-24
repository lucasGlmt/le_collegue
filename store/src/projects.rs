//! What colleagues do together, and who did what.

use std::time::SystemTime;

use engine::project::trace;
use engine::{Activity, Entry, Event, Member, Mission, OpenProject, Project};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use uuid::Uuid;

use crate::{Store, StoreError, from_nanos, to_nanos};

/// A project, as it is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectOverview {
    /// Its name and id.
    pub project: Project,
    /// When it was opened first.
    pub created_at: SystemTime,
    /// When something was last done in it.
    pub updated_at: SystemTime,
    /// Number of activities in its history.
    pub history_len: usize,
}

const SELECT_PROJECT: &str = "SELECT id, name, created_at,
    coalesce((SELECT at FROM project_history WHERE project_id = projects.id
        ORDER BY position DESC LIMIT 1), created_at) AS updated_at,
    (SELECT count(*) FROM project_history WHERE project_id = projects.id) FROM projects";

impl Store {
    /// Lists all projects, the latest active first.
    ///
    /// # Errors
    ///
    /// Any [`StoreError`].
    pub fn projects(&self) -> Result<Vec<ProjectOverview>, StoreError> {
        let sql = format!("{SELECT_PROJECT} ORDER BY updated_at DESC, rowid DESC");
        let mut statement = self.connection.prepare_cached(&sql)?;
        let mut rows = statement.query([])?;
        let mut projects = Vec::new();
        while let Some(row) = rows.next()? {
            projects.push(overview(row)?);
        }
        Ok(projects)
    }

    /// Reads a project. `None` if it does not exist.
    ///
    /// # Errors
    ///
    /// Any [`StoreError`].
    pub fn project(&self, id: Uuid) -> Result<Option<ProjectOverview>, StoreError> {
        self.connection
            .query_row(
                &format!("{SELECT_PROJECT} WHERE id = ?1"),
                [id.to_string()],
                |row| Ok(overview(row)),
            )
            .optional()?
            .transpose()
    }

    /// Reads at most `limit` activities of a project from the position `from`, oldest
    /// first. Empty if it does not exist.
    ///
    /// # Errors
    ///
    /// Any [`StoreError`].
    pub fn project_history(
        &self,
        id: Uuid,
        from: usize,
        limit: usize,
    ) -> Result<Vec<Activity>, StoreError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT at, mission_id, colleague_id, colleague_name, action FROM project_history
             WHERE project_id = ?1 AND position >= ?2 ORDER BY position LIMIT ?3",
        )?;
        let mut rows = statement.query(params![id.to_string(), from, limit])?;
        let mut history = Vec::new();
        while let Some(row) = rows.next()? {
            history.push(activity(row)?);
        }
        Ok(history)
    }

    /// Reads a project with its first activity and the `latest` ones, for those who
    /// work on it. `None` if it does not exist.
    ///
    /// # Errors
    ///
    /// Any [`StoreError`].
    pub fn open_project(&self, id: Uuid, latest: usize) -> Result<Option<OpenProject>, StoreError> {
        let Some(overview) = self.project(id)? else {
            return Ok(None);
        };
        let from = overview.history_len.saturating_sub(latest).max(1);
        let mut history = self.project_history(id, 0, 1)?;
        history.extend(self.project_history(id, from, latest)?);
        Ok(Some(OpenProject {
            project: overview.project,
            folder: None,
            history,
            omitted: from - 1,
        }))
    }

    /// Deletes a project and its history, but no file. Returns whether it existed.
    ///
    /// # Errors
    ///
    /// Any [`StoreError`].
    pub fn delete_project(&mut self, id: Uuid) -> Result<bool, StoreError> {
        let id = id.to_string();
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute("DELETE FROM project_history WHERE project_id = ?1", [&id])?;
        let deleted = transaction.execute("DELETE FROM projects WHERE id = ?1", [&id])?;
        transaction.commit()?;
        Ok(deleted > 0)
    }
}

/// Adds to the projects what was done in a mission since the entry `from` of its
/// journal. What concerns a project deleted meanwhile is forgotten.
pub(crate) fn save(
    connection: &Connection,
    mission: &Mission,
    journal: &[Entry],
    from: usize,
) -> Result<(), StoreError> {
    let traces = trace(mission, journal, from);
    for entry in journal.iter().skip(from) {
        if let Event::ProjectOpened { project } = &entry.event {
            connection.execute(
                "INSERT INTO projects (id, name, created_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (id) DO NOTHING",
                params![project.id.to_string(), project.name, to_nanos(entry.at)?],
            )?;
        }
    }
    if traces.is_empty() {
        return Ok(());
    }

    let colleague = mission.colleague_id().map(|id| id.to_string());
    let mut statement = connection.prepare_cached(
        "INSERT INTO project_history
             (project_id, position, at, mission_id, colleague_id, colleague_name, action)
         SELECT id,
             (SELECT coalesce(max(position) + 1, 0) FROM project_history WHERE project_id = ?1),
             ?2, ?3, ?4, (SELECT name FROM colleagues WHERE id = ?4), ?5
         FROM projects WHERE id = ?1",
    )?;
    for trace in traces {
        statement.execute(params![
            trace.project.to_string(),
            to_nanos(trace.at)?,
            mission.id().to_string(),
            colleague.as_ref().filter(|_| !trace.action.is_human()),
            serde_json::to_string(&trace.action)?,
        ])?;
    }
    Ok(())
}

fn overview(row: &Row<'_>) -> Result<ProjectOverview, StoreError> {
    Ok(ProjectOverview {
        project: Project {
            id: uuid(row.get(0)?)?,
            name: row.get(1)?,
        },
        created_at: from_nanos(row.get(2)?)?,
        updated_at: from_nanos(row.get(3)?)?,
        history_len: row.get(4)?,
    })
}

fn activity(row: &Row<'_>) -> Result<Activity, StoreError> {
    let author = match (row.get(2)?, row.get(3)?) {
        (Some(id), Some(name)) => Some(Member {
            id: uuid(id)?,
            name,
        }),
        _ => None,
    };
    Ok(Activity {
        at: from_nanos(row.get(0)?)?,
        mission: uuid(row.get(1)?)?,
        author,
        action: serde_json::from_str(&row.get::<_, String>(4)?)?,
    })
}

fn uuid(id: String) -> Result<Uuid, StoreError> {
    Ok(serde_json::from_value(id.into())?)
}
