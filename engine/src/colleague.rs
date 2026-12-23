//! The agent that missions are given to.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// Longest instructions that a colleague can be given, in characters: they are
/// sent to the LLM at each decision.
pub const MAX_INSTRUCTIONS: usize = 4_000;

/// Errors returned when creating a [`Colleague`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ColleagueError {
    /// The name is empty or only contains whitespace.
    #[error("a colleague's name can't be blank")]
    BlankName,
    /// The instructions are longer than [`MAX_INSTRUCTIONS`].
    #[error("a colleague's instructions can't exceed {MAX_INSTRUCTIONS} characters")]
    InstructionsTooLong,
}

/// A proactive agent, identified by a unique id.
///
/// Two colleagues may share a name: only [`id`](Self::id) identifies them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ColleagueData")]
pub struct Colleague {
    id: Uuid,
    name: String,
    #[serde(default)]
    instructions: String,
}

/// A deserialized [`Colleague`] that is not validated yet.
#[derive(Deserialize)]
struct ColleagueData {
    id: Uuid,
    name: String,
    #[serde(default)]
    instructions: String,
}

impl TryFrom<ColleagueData> for Colleague {
    type Error = ColleagueError;

    fn try_from(data: ColleagueData) -> Result<Self, ColleagueError> {
        Ok(Self {
            id: data.id,
            ..Self::new(data.name)?.with_instructions(data.instructions)?
        })
    }
}

impl Colleague {
    /// Creates a colleague with a random id. The name is kept as given.
    ///
    /// # Errors
    ///
    /// Returns [`ColleagueError::BlankName`] if `name` is empty or only
    /// contains whitespace.
    pub fn new(name: impl Into<String>) -> Result<Self, ColleagueError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(ColleagueError::BlankName);
        }

        Ok(Self {
            id: Uuid::new_v4(),
            name,
            instructions: String::new(),
        })
    }

    /// Replaces the instructions: its role and how to behave, whatever its
    /// missions. Empty if there is nothing to say.
    ///
    /// # Errors
    ///
    /// Returns [`ColleagueError::InstructionsTooLong`].
    pub fn with_instructions(
        mut self,
        instructions: impl Into<String>,
    ) -> Result<Self, ColleagueError> {
        let instructions = instructions.into();
        if instructions.chars().count() > MAX_INSTRUCTIONS {
            return Err(ColleagueError::InstructionsTooLong);
        }
        self.instructions = instructions;
        Ok(self)
    }

    /// The colleague's unique id.
    pub fn id(&self) -> Uuid {
        self.id
    }

    /// The colleague's display name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its role and how to behave, whatever its missions. May be empty.
    pub fn instructions(&self) -> &str {
        &self.instructions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_keeps_the_name() {
        assert_eq!(Colleague::new("Ada").unwrap().name(), "Ada");
    }

    #[test]
    fn same_name_gives_distinct_ids() {
        let a = Colleague::new("Ada").unwrap();
        let b = Colleague::new("Ada").unwrap();
        assert_ne!(a.id(), b.id());
    }

    #[test]
    fn blank_names_are_rejected() {
        for name in ["", "   ", "\t\n"] {
            assert_eq!(
                Colleague::new(name).unwrap_err(),
                ColleagueError::BlankName,
                "{name:?}"
            );
        }
    }
}
