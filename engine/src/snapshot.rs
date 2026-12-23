//! Saving an engine, to resume it after a restart.

use serde::{Deserialize, Serialize};

use crate::{Entry, Memory, Mission, State};

/// Everything needed to resume an [`Engine`](crate::Engine), except its brain,
/// skills and limits.
///
/// Get it with [`Engine::snapshot`](crate::Engine::snapshot) and use it with
/// [`Engine::restore`](crate::Engine::restore). The `store` crate keeps it in a
/// database, and [`serde`] allows to store it anywhere else.
///
/// It contains the whole journal, skill inputs and outputs included: store it
/// as carefully as the data your skills handle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    mission: Mission,
    state: State,
    journal: Vec<Entry>,
    #[serde(default)]
    memory: Memory,
}

impl Snapshot {
    /// Builds a snapshot from the parts of a previous one, without any note.
    pub fn new(mission: Mission, state: State, journal: Vec<Entry>) -> Self {
        Self {
            mission,
            state,
            journal,
            memory: Memory::default(),
        }
    }

    /// Replaces the notes.
    pub fn with_memory(mut self, memory: Memory) -> Self {
        self.memory = memory;
        self
    }

    /// The mission.
    pub fn mission(&self) -> &Mission {
        &self.mission
    }

    /// What the engine was doing. Unlike [`Engine::state`](crate::Engine::state),
    /// it ignores whether the mission is paused or over.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// What happened, oldest first.
    pub fn journal(&self) -> &[Entry] {
        &self.journal
    }

    /// The notes of the mission.
    pub fn memory(&self) -> &Memory {
        &self.memory
    }

    pub(crate) fn into_parts(self) -> (Mission, State, Vec<Entry>, Memory) {
        (self.mission, self.state, self.journal, self.memory)
    }
}
