//! Stores colleagues, missions, their journal, their notes and projects in a SQLite database.
//!
//! ```no_run
//! use engine::Engine;
//! use store::Store;
//!
//! # fn example(mut engine: Engine, brain: impl engine::Brain + 'static) -> Result<(), store::StoreError> {
//! let mut store = Store::open("agents.db")?;
//!
//! // Save after each step...
//! let now = std::time::SystemTime::now();
//! engine.tick_with(now, |engine| store.save(&engine.snapshot()))?;
//!
//! // ... and resume later.
//! if let Some(snapshot) = store.load(engine.mission().id())? {
//!     let engine = Engine::restore(snapshot, brain);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Upgrades
//!
//! Opening a database created by a previous version upgrades it, after copying
//! it to a `.bak` file in the same directory. If this fails, the database is
//! left as it was. A database created by a newer version is refused.
//!
//! # Several programs
//!
//! Any program can read the database while agents run. But each running agent
//! has its own state in memory, so a mission must only be saved by the program
//! that runs it: see [`StoreError::Conflict`].

#![warn(missing_docs)]

mod backups;
mod leaves;
mod migrations;
mod models;
mod plugins;
mod projects;
mod rounds;
mod sites;
mod spending;

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, io};

use engine::{
    Colleague, Entry, Memory, Mission, MissionStatus, Note, Promise, Snapshot, Sprint, State,
};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde_json::{Value, json};
use thiserror::Error;
use uuid::Uuid;

pub use backups::back_up;
pub use leaves::Leave;
pub use plugins::Account;
pub use projects::ProjectOverview;
pub use rounds::Round;
pub use spending::{Expense, Spending};

/// Errors returned by a [`Store`].
#[derive(Debug, Error)]
pub enum StoreError {
    /// Any error from SQLite.
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// The directory or the backup of the database can't be written.
    #[error("can't write the database: {0}")]
    Io(#[from] io::Error),
    /// The database holds something this version can't read.
    #[error("invalid data: {0}")]
    InvalidData(#[from] serde_json::Error),
    /// A time is before 1970 or after 2262.
    #[error("a time is out of range")]
    TimeOutOfRange,
    /// The database was created by a newer version of the program.
    #[error("database has version {found}, but only {supported} is supported: update the program")]
    TooRecent {
        /// Version of the database.
        found: usize,
        /// Latest version supported by this program.
        supported: usize,
    },
    /// A migration left references to missing rows, and was cancelled.
    #[error("a migration broke references between tables")]
    BrokenMigration,
    /// A project can't be created.
    #[error(transparent)]
    Project(#[from] engine::ProjectError),
    /// Another project has this name.
    #[error("another project has this name")]
    NameTaken,
    /// The stored journal has entries that the saved one does not: the same
    /// mission is also being run elsewhere. Nothing was saved.
    #[error("mission {0} was changed by someone else")]
    Conflict(Uuid),
}

/// A mission without its journal, as listed by [`Store::missions`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionOverview {
    /// The mission.
    pub mission: Mission,
    /// What its agent is doing, or waiting for.
    pub state: State,
    /// Number of entries in its journal.
    pub journal_len: usize,
    /// Position in the journal of the approval or the answer that the agent waits
    /// for, see [`Engine::pending_request`](engine::Engine::pending_request).
    pub pending_request: Option<usize>,
    /// The sprint that is running, see [`Engine::sprint`](engine::Engine::sprint).
    pub sprint: Option<Sprint>,
    /// See [`Engine::promises`](engine::Engine::promises).
    pub promises: Vec<Promise>,
    /// Its model, if it is not the one of its colleague. See
    /// [`Store::save_mission_model`].
    pub model: Option<String>,
}

/// A message read by the human and all colleagues, see [`Store::general`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneralMessage {
    /// When it was written.
    pub at: SystemTime,
    /// The colleague who wrote it, or `None` for the human.
    pub author: Option<Uuid>,
    /// What it says.
    pub text: String,
}

/// A SQLite database.
pub struct Store {
    connection: Connection,
}

impl Store {
    /// Opens a database, creating or upgrading it if needed.
    ///
    /// # Errors
    ///
    /// Any [`StoreError`], notably [`TooRecent`](StoreError::TooRecent).
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref();
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)?;
        }

        let mut connection = Connection::open(path)?;
        migrations::run(&mut connection, path, migrations::ALL)?;
        projects::name_apart(&mut connection)?;
        // Lets others read while we write.
        connection.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
        connection.pragma_update(None, "foreign_keys", true)?;
        Ok(Self { connection })
    }

    /// Adds a colleague, or updates its name and instructions.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn save_colleague(&mut self, colleague: &Colleague) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT INTO colleagues (id, name, instructions) VALUES (?1, ?2, ?3)
             ON CONFLICT (id) DO UPDATE SET
                 name = excluded.name,
                 instructions = excluded.instructions",
            params![
                colleague.id().to_string(),
                colleague.name(),
                colleague.instructions(),
            ],
        )?;
        Ok(())
    }

    /// All colleagues, oldest first.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn colleagues(&self) -> Result<Vec<Colleague>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, name, instructions FROM colleagues ORDER BY rowid")?;
        let mut rows = statement.query([])?;

        let mut colleagues = Vec::new();
        while let Some(row) = rows.next()? {
            colleagues.push(serde_json::from_value(json!({
                "id": row.get::<_, String>(0)?,
                "name": row.get::<_, String>(1)?,
                "instructions": row.get::<_, String>(2)?,
            }))?);
        }
        Ok(colleagues)
    }

    /// Deletes a colleague and its conversation, including what it wrote in the
    /// general channel. Its missions are kept, without any colleague, as well as
    /// what it spent. Returns whether it was stored.
    ///
    /// # Errors
    ///
    /// Any error from SQLite. Nothing is then deleted.
    pub fn delete_colleague(&mut self, id: Uuid) -> Result<bool, StoreError> {
        let id = id.to_string();
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute(
            "UPDATE spending SET mission_id = NULL WHERE mission_id IN (
                 SELECT id FROM missions WHERE colleague_id = ?1 AND is_conversation = 1
             )",
            [&id],
        )?;
        transaction.execute(
            "UPDATE spending SET colleague_id = NULL WHERE colleague_id = ?1",
            [&id],
        )?;
        for table in ["journal", "notes"] {
            transaction.execute(
                &format!(
                    "DELETE FROM {table} WHERE mission_id IN (
                         SELECT id FROM missions WHERE colleague_id = ?1 AND is_conversation = 1
                     )"
                ),
                [&id],
            )?;
        }
        transaction.execute(
            "DELETE FROM missions WHERE colleague_id = ?1 AND is_conversation = 1",
            [&id],
        )?;
        transaction.execute(
            "UPDATE missions SET colleague_id = NULL WHERE colleague_id = ?1",
            [&id],
        )?;
        let deleted = transaction.execute("DELETE FROM colleagues WHERE id = ?1", [&id])?;
        transaction.commit()?;
        Ok(deleted > 0)
    }

    /// Adds a mission, or updates it: only new journal entries are written.
    ///
    /// Its colleague must have been [saved](Self::save_colleague) before.
    ///
    /// # Errors
    ///
    /// Any [`StoreError`]. Nothing is then saved.
    pub fn save(&mut self, snapshot: &Snapshot) -> Result<(), StoreError> {
        let mission = snapshot.mission();
        let id = mission.id().to_string();
        let wake_at = match snapshot.state() {
            State::Sleeping { until } => Some(to_nanos(*until)?),
            _ => None,
        };

        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute(
            "INSERT INTO missions
                 (id, colleague_id, objective, status, state, wake_at, is_conversation)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (id) DO UPDATE SET
                 colleague_id = excluded.colleague_id,
                 objective = excluded.objective,
                 status = excluded.status,
                 state = excluded.state,
                 wake_at = excluded.wake_at",
            params![
                id,
                mission.colleague_id().map(|id| id.to_string()),
                mission.objective(),
                mission.status().to_string(),
                serde_json::to_string(snapshot.state())?,
                wake_at,
                mission.is_conversation(),
            ],
        )?;

        // The journal only grows, so if the last stored entry is ours, all are.
        let last = transaction
            .query_row(
                "SELECT position, at, event FROM journal
                 WHERE mission_id = ?1 ORDER BY position DESC LIMIT 1",
                [&id],
                |row| Ok((row.get::<_, usize>(0)?, entry(row, 1)?)),
            )
            .optional()?;
        let stored = match last {
            None => 0,
            Some((position, entry)) => {
                if snapshot.journal().get(position) != Some(&entry?) {
                    return Err(StoreError::Conflict(mission.id()));
                }
                position + 1
            }
        };

        for (position, entry) in snapshot.journal().iter().enumerate().skip(stored) {
            let event = serde_json::to_value(&entry.event)?;
            transaction.execute(
                "INSERT INTO journal (mission_id, position, at, kind, event)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    id,
                    position,
                    to_nanos(entry.at)?,
                    kind(&event),
                    event.to_string(),
                ],
            )?;
        }

        projects::save(&transaction, mission, snapshot.journal(), stored)?;

        if notes(&transaction, &id)? != *snapshot.memory() {
            transaction.execute("DELETE FROM notes WHERE mission_id = ?1", [&id])?;
            for (title, note) in snapshot.memory().iter() {
                transaction.execute(
                    "INSERT INTO notes (mission_id, title, text, author, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        id,
                        title,
                        note.text,
                        serde_json::to_value(note.author)?.as_str(),
                        to_nanos(note.updated_at)?,
                    ],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Loads a mission, its journal and its notes, to give to
    /// [`Engine::restore`](engine::Engine::restore). `None` if it is not stored.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn load(&self, mission_id: Uuid) -> Result<Option<Snapshot>, StoreError> {
        let id = mission_id.to_string();
        // All queries must see the same version of the data.
        let transaction = self.connection.unchecked_transaction()?;

        let Some(mission) = transaction
            .query_row(&format!("{SELECT_MISSION} WHERE id = ?1"), [&id], |row| {
                Ok(mission(row))
            })
            .optional()?
        else {
            return Ok(None);
        };
        let (mission, state, len) = mission?;
        let journal = journal(&transaction, &id, 0, len)?;
        let memory = notes(&transaction, &id)?;
        Ok(Some(
            Snapshot::new(mission, state, journal).with_memory(memory),
        ))
    }

    /// Reads up to `limit` entries of a mission's journal, oldest first,
    /// starting at the position `from` (0 being the first one).
    ///
    /// Empty if the mission is not stored.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn journal(
        &self,
        mission_id: Uuid,
        from: usize,
        limit: usize,
    ) -> Result<Vec<Entry>, StoreError> {
        journal(&self.connection, &mission_id.to_string(), from, limit)
    }

    /// The notes of a mission. Empty if it is not stored.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn notes(&self, mission_id: Uuid) -> Result<Memory, StoreError> {
        notes(&self.connection, &mission_id.to_string())
    }

    /// The notes of the conversation with a colleague: what it knows whatever its
    /// missions. Empty if it is not stored.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn colleague_notes(&self, colleague_id: Uuid) -> Result<Memory, StoreError> {
        let conversation: Option<String> = self
            .connection
            .query_row(
                "SELECT id FROM missions WHERE colleague_id = ?1 AND is_conversation = 1",
                [colleague_id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        match conversation {
            Some(id) => notes(&self.connection, &id),
            None => Ok(Memory::default()),
        }
    }

    /// Saves what the human wrote to all colleagues. This does not give it to
    /// them.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::TimeOutOfRange`].
    pub fn save_announcement(&mut self, at: SystemTime, text: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT INTO announcements (at, text) VALUES (?1, ?2)",
            params![to_nanos(at)?, text],
        )?;
        Ok(())
    }

    /// The last `limit` messages of the general channel, oldest first: those of
    /// the human, and those that agents wrote there according to their journal.
    ///
    /// # Errors
    ///
    /// Any error from SQLite.
    pub fn general(&self, limit: usize) -> Result<Vec<GeneralMessage>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT at, NULL AS author, text, 0 AS source, id AS position FROM announcements
             UNION ALL
             SELECT at, colleague_id, json_extract(event, '$.agent_said.text'),
                 missions.rowid, position
             FROM journal JOIN missions ON missions.id = mission_id
             WHERE kind = 'agent_said' AND colleague_id IS NOT NULL
                 AND json_extract(event, '$.agent_said.channel') = 'general'
             ORDER BY at DESC, source DESC, position DESC LIMIT ?1",
        )?;
        let mut rows = statement.query([limit])?;

        let mut messages = Vec::new();
        while let Some(row) = rows.next()? {
            let author: Option<String> = row.get(1)?;
            messages.push(GeneralMessage {
                at: from_nanos(row.get(0)?)?,
                author: serde_json::from_value(author.into())?,
                text: row.get(2)?,
            });
        }
        messages.reverse();
        Ok(messages)
    }

    /// Number of messages of agents that the human has not read, by colleague, or
    /// `None` for the general channel. What missions report counts as one. Those without any are left out.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn unread(&self) -> Result<HashMap<Option<Uuid>, usize>, StoreError> {
        let mut statement = self.connection.prepare(
            "WITH said AS (
                 SELECT colleague_id, at, is_conversation,
                     json_extract(event, '$.agent_said.channel') = 'general' AS is_general
                 FROM journal JOIN missions ON missions.id = mission_id
                 WHERE kind = 'agent_said' AND colleague_id IS NOT NULL
             )
             SELECT colleague_id, COUNT(*)
             FROM (
                 SELECT colleague_id, at FROM said
                 WHERE is_conversation = 1 AND is_general IS NOT 1
                 UNION ALL
                 SELECT colleague_id, at
                 FROM journal JOIN missions ON missions.id = mission_id
                 WHERE kind = 'mission_reported' AND colleague_id IS NOT NULL
                     AND json_extract(event, '$.mission_reported.report.sprint') IS NULL
             ) JOIN colleagues ON colleagues.id = colleague_id
             WHERE at > read_until
             GROUP BY colleague_id
             UNION ALL
             SELECT NULL, COUNT(*) FROM said
             WHERE is_general = 1 AND at > (SELECT read_until FROM general_channel)
             HAVING COUNT(*) > 0",
        )?;
        let mut rows = statement.query([])?;

        let mut unread = HashMap::new();
        while let Some(row) = rows.next()? {
            let colleague: Option<String> = row.get(0)?;
            unread.insert(serde_json::from_value(colleague.into())?, row.get(1)?);
        }
        Ok(unread)
    }

    /// Remembers that the human read what a colleague wrote in its conversation,
    /// or the general channel if it is `None`, until this time. An earlier time
    /// than before changes nothing.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::TimeOutOfRange`].
    pub fn mark_read(
        &mut self,
        colleague: Option<Uuid>,
        until: SystemTime,
    ) -> Result<(), StoreError> {
        let until = to_nanos(until)?;
        match colleague {
            Some(id) => self.connection.execute(
                "UPDATE colleagues SET read_until = MAX(read_until, ?1) WHERE id = ?2",
                params![until, id.to_string()],
            )?,
            None => self.connection.execute(
                "UPDATE general_channel SET read_until = MAX(read_until, ?1)",
                [until],
            )?,
        };
        Ok(())
    }

    /// A mission without its journal. `None` if it is not stored.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn mission(&self, id: Uuid) -> Result<Option<MissionOverview>, StoreError> {
        self.connection
            .query_row(
                &format!("{SELECT_MISSION} WHERE id = ?1"),
                [id.to_string()],
                |row| Ok(overview(row)),
            )
            .optional()?
            .transpose()
    }

    /// All missions, oldest first, without their journal.
    ///
    /// # Errors
    ///
    /// Any error from SQLite, or [`StoreError::InvalidData`].
    pub fn missions(&self) -> Result<Vec<MissionOverview>, StoreError> {
        let mut statement = self
            .connection
            .prepare(&format!("{SELECT_MISSION} ORDER BY rowid"))?;
        let mut rows = statement.query([])?;

        let mut missions = Vec::new();
        while let Some(row) = rows.next()? {
            missions.push(overview(row)?);
        }
        Ok(missions)
    }
}

const SELECT_MISSION: &str = "SELECT id, colleague_id, objective, status, state, is_conversation,
    (SELECT count(*) FROM journal WHERE mission_id = missions.id),
    CASE WHEN state LIKE '{\"awaiting_%' THEN (
        SELECT position FROM journal
        WHERE mission_id = missions.id AND kind IN ('approval_requested', 'human_asked')
        ORDER BY position DESC LIMIT 1
    ) END,
    (SELECT json_extract(event, '$.sprint_changed.sprint') FROM journal
        WHERE mission_id = missions.id AND kind = 'sprint_changed'
        ORDER BY position DESC LIMIT 1),
    (SELECT json_extract(event, '$.promise_changed.open') FROM journal
        WHERE mission_id = missions.id AND kind = 'promise_changed'
        ORDER BY position DESC LIMIT 1),
    model FROM missions";

fn journal(
    connection: &Connection,
    mission_id: &str,
    from: usize,
    limit: usize,
) -> Result<Vec<Entry>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT at, event FROM journal
         WHERE mission_id = ?1 AND position >= ?2 ORDER BY position LIMIT ?3",
    )?;
    let mut rows = statement.query(params![mission_id, from, limit])?;

    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        entries.push(entry(row, 0)??);
    }
    Ok(entries)
}

fn notes(connection: &Connection, mission_id: &str) -> Result<Memory, StoreError> {
    let mut statement = connection
        .prepare("SELECT title, text, author, updated_at FROM notes WHERE mission_id = ?1")?;
    let mut rows = statement.query([mission_id])?;

    let mut notes = Vec::new();
    while let Some(row) = rows.next()? {
        let note = Note {
            text: row.get(1)?,
            author: serde_json::from_value(Value::String(row.get(2)?))?,
            updated_at: from_nanos(row.get(3)?)?,
        };
        notes.push((row.get(0)?, note));
    }
    Ok(notes.into_iter().collect())
}

/// Reads a row of [`SELECT_MISSION`].
fn overview(row: &Row<'_>) -> Result<MissionOverview, StoreError> {
    let (mission, state, journal_len) = mission(row)?;
    let state = match mission.status() {
        MissionStatus::Active if mission.colleague_id().is_none() => State::Unassigned,
        MissionStatus::Active => state,
        status => State::Inactive(status),
    };
    let pending_request = match state {
        State::AwaitingApproval { .. } | State::AwaitingAnswer { .. } => row.get(7)?,
        _ => None,
    };
    let sprint = match row.get::<_, Option<String>>(8)? {
        Some(sprint) if !mission.status().is_terminal() => serde_json::from_str(&sprint)?,
        _ => None,
    };
    let promises = match row.get::<_, Option<String>>(9)? {
        Some(promises) if !mission.status().is_terminal() => serde_json::from_str(&promises)?,
        _ => Vec::new(),
    };
    Ok(MissionOverview {
        model: row.get(10)?,
        promises,
        sprint: sprint.filter(Sprint::is_running),
        mission,
        state,
        journal_len,
        pending_request,
    })
}

/// Reads a row of [`SELECT_MISSION`]: the mission, the raw state of its engine
/// and the length of its journal.
fn mission(row: &Row<'_>) -> Result<(Mission, State, usize), StoreError> {
    let mission = serde_json::from_value(json!({
        "id": row.get::<_, String>(0)?,
        "colleague_id": row.get::<_, Option<String>>(1)?,
        "objective": row.get::<_, String>(2)?,
        "status": row.get::<_, String>(3)?,
        "is_conversation": row.get::<_, bool>(5)?,
    }))?;
    let state = serde_json::from_str(&row.get::<_, String>(4)?)?;
    Ok((mission, state, row.get(6)?))
}

/// Reads the `at` and `event` columns, the first one being at `index`.
fn entry(row: &Row<'_>, index: usize) -> rusqlite::Result<Result<Entry, StoreError>> {
    let at: i64 = row.get(index)?;
    let event: String = row.get(index + 1)?;
    Ok(from_nanos(at).and_then(|at| {
        let event = serde_json::from_str(&event)?;
        Ok(Entry { at, event })
    }))
}

/// Name of a serialized [`engine::Event`]: `"name"` or `{"name": {...}}`.
fn kind(event: &Value) -> Option<&str> {
    match event {
        Value::Object(fields) => fields.keys().next().map(String::as_str),
        event => event.as_str(),
    }
}

fn to_nanos(time: SystemTime) -> Result<i64, StoreError> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_nanos()).ok())
        .ok_or(StoreError::TimeOutOfRange)
}

fn from_nanos(nanos: i64) -> Result<SystemTime, StoreError> {
    let nanos = u64::try_from(nanos).map_err(|_| StoreError::TimeOutOfRange)?;
    Ok(UNIX_EPOCH + Duration::from_nanos(nanos))
}
