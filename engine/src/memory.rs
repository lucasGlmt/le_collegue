//! What an agent keeps in mind during a whole mission.

use std::collections::BTreeMap;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Maximum number of notes.
pub const MAX_NOTES: usize = 20;
/// Maximum length of a title, in characters.
pub const MAX_TITLE: usize = 80;
/// Maximum length of a text, in characters.
pub const MAX_TEXT: usize = 1_000;

/// Errors returned when changing a [`Memory`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MemoryError {
    /// The title or the text is empty.
    #[error("a note needs a title and a text")]
    Blank,
    /// The title is longer than [`MAX_TITLE`].
    #[error("the title is too long: at most {MAX_TITLE} characters")]
    TitleTooLong,
    /// The text is longer than [`MAX_TEXT`].
    #[error("the text is too long: at most {MAX_TEXT} characters")]
    TextTooLong,
    /// There are already [`MAX_NOTES`] notes.
    #[error("there are already {MAX_NOTES} notes: merge or delete some first")]
    Full,
    /// An agent can't change what a human wrote.
    #[error("the note {0:?} was written by the human: it can't be changed")]
    Protected(String),
    /// There is no such note.
    #[error("there is no note {0:?}")]
    Unknown(String),
}

/// Who wrote a [`Note`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    /// The agent: a reminder to itself. It may come from what it read, so it is
    /// not to be trusted more than that.
    Agent,
    /// A human: an instruction.
    Human,
}

/// Something to remember.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// The last one who wrote it.
    pub author: Author,
    /// What to remember.
    pub text: String,
    /// When it was last written.
    pub updated_at: SystemTime,
}

/// The notes of a mission, by title.
///
/// A brain can't be given a whole journal once it is long. Notes are always
/// given to it, so they are few and short.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Memory {
    notes: BTreeMap<String, Note>,
}

impl Memory {
    /// Writes a note, replacing the one with the same title.
    ///
    /// # Errors
    ///
    /// Any [`MemoryError`] but [`Unknown`](MemoryError::Unknown).
    pub fn save(
        &mut self,
        now: SystemTime,
        author: Author,
        title: &str,
        text: &str,
    ) -> Result<(), MemoryError> {
        let (title, text) = (title.trim(), text.trim());
        if title.is_empty() || text.is_empty() {
            return Err(MemoryError::Blank);
        }
        if title.chars().count() > MAX_TITLE {
            return Err(MemoryError::TitleTooLong);
        }
        if text.chars().count() > MAX_TEXT {
            return Err(MemoryError::TextTooLong);
        }
        match self.notes.get(title) {
            Some(note) => note.check_author(author, title)?,
            None if self.notes.len() >= MAX_NOTES => return Err(MemoryError::Full),
            None => {}
        }

        let note = Note {
            author,
            text: text.into(),
            updated_at: now,
        };
        self.notes.insert(title.into(), note);
        Ok(())
    }

    /// Deletes a note.
    ///
    /// # Errors
    ///
    /// [`MemoryError::Unknown`] or [`MemoryError::Protected`].
    pub fn delete(&mut self, author: Author, title: &str) -> Result<(), MemoryError> {
        let title = title.trim();
        self.notes
            .get(title)
            .ok_or_else(|| MemoryError::Unknown(title.into()))?
            .check_author(author, title)?;
        self.notes.remove(title);
        Ok(())
    }

    /// The notes and their titles, in the order of the titles.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Note)> {
        self.notes
            .iter()
            .map(|(title, note)| (title.as_str(), note))
    }
}

impl Note {
    /// Checks that `author` can change this note.
    fn check_author(&self, author: Author, title: &str) -> Result<(), MemoryError> {
        match (self.author, author) {
            (Author::Human, Author::Agent) => Err(MemoryError::Protected(title.into())),
            _ => Ok(()),
        }
    }
}

/// Rebuilds a memory from its saved notes, without checking them.
impl FromIterator<(String, Note)> for Memory {
    fn from_iter<I: IntoIterator<Item = (String, Note)>>(notes: I) -> Self {
        Self {
            notes: notes.into_iter().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    const NOW: SystemTime = UNIX_EPOCH;

    #[test]
    fn note_is_replaced_by_title() {
        let mut memory = Memory::default();
        memory.save(NOW, Author::Agent, " done ", " one\n").unwrap();
        let later = NOW + Duration::from_secs(1);
        memory.save(later, Author::Agent, "done", "two").unwrap();

        let note = Note {
            author: Author::Agent,
            text: "two".into(),
            updated_at: later,
        };
        assert_eq!(memory.iter().collect::<Vec<_>>(), [("done", &note)]);
        memory.delete(Author::Agent, "done").unwrap();
        assert_eq!(memory, Memory::default());
    }

    #[test]
    fn agent_cannot_change_what_a_human_wrote() {
        let mut memory = Memory::default();
        memory.save(NOW, Author::Agent, "tone", "formal").unwrap();
        // Correcting a note of the agent makes it an instruction.
        memory.save(NOW, Author::Human, "tone", "casual").unwrap();
        let before = memory.clone();

        let protected = MemoryError::Protected("tone".into());
        assert_eq!(
            memory.save(NOW, Author::Agent, "tone", "rude"),
            Err(protected.clone())
        );
        assert_eq!(memory.delete(Author::Agent, "tone"), Err(protected));
        assert_eq!(memory, before);

        memory.delete(Author::Human, "tone").unwrap();
    }

    #[test]
    fn memory_is_limited() {
        let mut memory = Memory::default();
        let mut save = |title: &str, text: &str| memory.save(NOW, Author::Human, title, text);

        assert_eq!(save(" ", "text"), Err(MemoryError::Blank));
        assert_eq!(save("title", "\n"), Err(MemoryError::Blank));
        assert_eq!(
            save(&"é".repeat(MAX_TITLE + 1), "text"),
            Err(MemoryError::TitleTooLong)
        );
        assert_eq!(
            save("title", &"é".repeat(MAX_TEXT + 1)),
            Err(MemoryError::TextTooLong)
        );

        for i in 0..MAX_NOTES {
            save(&i.to_string(), &"é".repeat(MAX_TEXT)).unwrap();
        }
        assert_eq!(save("one more", "text"), Err(MemoryError::Full));
        // Existing ones can still be updated.
        save("0", "text").unwrap();
    }

    #[test]
    fn unknown_note_cannot_be_deleted() {
        assert_eq!(
            Memory::default().delete(Author::Human, "x"),
            Err(MemoryError::Unknown("x".into()))
        );
    }
}
