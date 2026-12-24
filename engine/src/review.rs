//! A second look at what an agent made, by someone who did not make it.
//!
//! The reviewer starts from what the human asked, the documents and the data they come
//! from. It never sees the messages, the notes nor the reasoning of the author, which
//! would lead it to the same mistakes: a [`Dossier`] has no place for them.

use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::project::Action;
use crate::{Activity, BoxError, SkillInfo};

/// Most documents reviewed at once.
pub const MAX_FILES: usize = 5;
/// Most reviews in a row: then, the human gets the document with what is left.
pub const MAX_REVIEWS: usize = 2;
/// Most things that a reviewer reads by itself.
pub const MAX_READINGS: usize = 6;
/// Most problems told at once.
pub const MAX_FINDINGS: usize = 10;
/// Most sources given to the reviewer, the latest read first.
const MAX_SOURCES: usize = 12;
/// Most words of the human given to the reviewer, the first ones and the latest.
const MAX_REQUESTS: usize = 30;

/// Why a review can't start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ReviewError {
    /// There is nothing to review, or too much.
    #[error("a review is about 1 to {MAX_FILES} files")]
    InvalidFiles,
    /// It needs to know what the human asked.
    #[error("a review needs an open project")]
    NoProject,
    /// Reviewing without end would help nobody.
    #[error("there were already {MAX_REVIEWS} reviews")]
    TooMany,
}

/// A document, as someone would see it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    /// Path of the file.
    pub path: String,
    /// All it says.
    pub text: String,
    /// Its first pages, as PNG images. Empty if it has no layout.
    pub pages: Vec<Vec<u8>>,
    /// How many pages are not in [`pages`](Self::pages).
    pub omitted: usize,
}

/// Something that was read to make the documents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The skill that reads it.
    pub skill: String,
    /// What to give to this skill.
    pub input: String,
    /// What it held when it was read, if it is at hand.
    pub content: Option<String>,
}

/// Something that the reviewer read by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// The skill used.
    pub skill: String,
    /// What it was given.
    pub input: String,
    /// Its result, or why it failed.
    pub output: String,
}

/// All that a reviewer knows.
#[derive(Debug, Clone, Copy)]
pub struct Dossier<'a> {
    /// Current time.
    pub now: SystemTime,
    /// The words of the human, oldest first.
    pub requests: &'a [String],
    /// What is to review.
    pub documents: &'a [Document],
    /// What it was made from.
    pub sources: &'a [Source],
    /// What the reviewer read since.
    pub readings: &'a [Reading],
    /// What it can read with. Empty if it has to conclude now.
    pub skills: &'a [SkillInfo],
}

/// A problem in a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Where it is: the words of the document, or a place.
    pub quote: String,
    /// What is wrong.
    pub problem: String,
    /// What proves it.
    pub evidence: String,
}

/// The next move of a reviewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewDecision {
    /// Read something more.
    Read {
        /// Name of the skill.
        skill: String,
        /// Input given to the skill.
        input: String,
    },
    /// Give its opinion.
    Conclude {
        /// What it compared, and with what.
        checks: Vec<String>,
        /// Empty if all is right.
        findings: Vec<Finding>,
    },
}

/// What does not change during a review.
#[derive(Debug, Default)]
pub(crate) struct Material {
    pub requests: Vec<String>,
    pub documents: Vec<Document>,
    pub sources: Vec<Source>,
}

impl Material {
    /// Gathers what the reviewer needs. `is_reading` tells whether a skill only reads.
    pub fn gather(
        files: &[String],
        history: &[Activity],
        is_reading: impl Fn(&str) -> bool,
        read: impl Fn(&str) -> Result<Document, BoxError>,
        source: impl Fn(&str) -> Result<Document, BoxError>,
    ) -> Result<Self, String> {
        let documents = files
            .iter()
            .map(|path| read(path).map_err(|error| format!("{path}: {error}")))
            .collect::<Result<Vec<_>, _>>()?;

        // What was written on the way is not a source, but the work of an author.
        let mut made: Vec<&str> = files.iter().map(String::as_str).collect();
        let mut used = Vec::new();
        for activity in history {
            if let Action::Used { skill, input } = &activity.action {
                let input = input.strip_suffix(" …").unwrap_or(input).trim();
                match is_reading(skill) {
                    true => used.push((skill, input)),
                    false => made.push(input),
                }
            }
        }
        let mut sources: Vec<Source> = Vec::new();
        for (skill, input) in used.into_iter().rev() {
            let is_known = |source: &Source| source.skill == *skill && source.input == input;
            if made.contains(&input) || sources.iter().any(is_known) {
                continue;
            }
            if sources.len() == MAX_SOURCES {
                break;
            }
            sources.push(Source {
                skill: skill.clone(),
                input: input.into(),
                content: source(input).ok().map(|document| document.text),
            });
        }
        sources.reverse();

        let mut requests: Vec<String> = history
            .iter()
            .filter_map(|activity| match &activity.action {
                Action::Requested { text } => Some(text.clone()),
                Action::Answered { question, answer } => Some(format!("({question}) {answer}")),
                _ => None,
            })
            .collect();
        if let Some(extra) = requests.len().checked_sub(MAX_REQUESTS) {
            requests.drain(1..=extra);
        }
        Ok(Self {
            requests,
            documents,
            sources,
        })
    }
}
