//! Charts and files in messages, found in the same way wherever they are read.
//!
//! In the Markdown of a message, a chart is a block of code whose language is `chart`.
//! It holds what is shown, as JSON:
//!
//! ````text
//! ```chart
//! {"type": "bar", "title": "Visits", "labels": ["Mon", "Tue"],
//!  "series": [{"name": "Visits", "values": [120, 180]}]}
//! ```
//! ````
//!
//! A file is a block whose language is `file`, which only holds its path:
//!
//! ````text
//! ```file
//! reports/january.pdf
//! ```
//! ````
//!
//! Whoever does not know them shows these blocks, so nothing is lost.

#![warn(missing_docs)]

mod draw;

use serde::Deserialize;

pub use draw::{HEIGHT, SURFACE, WIDTH};

/// More colors would not be told apart.
const MAX_SERIES: usize = 4;
/// More would not be readable.
const MAX_VALUES: usize = 120;
/// Size of the longest text, in characters.
const MAX_TEXT: usize = 80;
/// Size of the longest path of a file, in characters.
const MAX_PATH: usize = 300;
/// Beyond this, computations lose their meaning.
const MAX_VALUE: f64 = 1e18;

/// Values to show.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Chart {
    #[serde(rename = "type")]
    kind: Kind,
    /// What it is about.
    pub title: String,
    #[serde(default)]
    unit: String,
    labels: Vec<Label>,
    series: Vec<Series>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    /// What changes over time.
    Line,
    /// Amounts to compare.
    Bar,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Series {
    #[serde(default)]
    name: String,
    /// Null where nothing is known.
    values: Vec<Option<f64>>,
}

/// Years are often written as numbers.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
enum Label {
    Text(String),
    Number(serde_json::Number),
}

impl Label {
    fn text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Number(number) => number.to_string(),
        }
    }
}

impl Chart {
    /// Reads what is in a block.
    ///
    /// # Errors
    ///
    /// Why it can't be drawn, for the agent that wrote it.
    pub fn parse(json: &str) -> Result<Self, String> {
        let chart: Self = serde_json::from_str(json).map_err(|error| error.to_string())?;
        chart.check()?;
        Ok(chart)
    }

    fn check(&self) -> Result<(), String> {
        let count = self.labels.len();
        if self.title.trim().is_empty() {
            return Err("the title is empty".into());
        }
        if self.series.is_empty() || self.series.len() > MAX_SERIES {
            return Err(format!("there must be 1 to {MAX_SERIES} series"));
        }
        let least = if self.kind == Kind::Line { 2 } else { 1 };
        if count < least {
            return Err(format!("there must be at least {least} labels"));
        }
        let values = match self.kind {
            Kind::Line => count,
            Kind::Bar => count * self.series.len(),
        };
        if values > MAX_VALUES {
            return Err(format!("there must be at most {MAX_VALUES} values"));
        }
        for series in &self.series {
            if series.values.len() != count {
                return Err(format!(
                    "{:?} has {} values for {count} labels",
                    series.name,
                    series.values.len()
                ));
            }
            if series.values.iter().flatten().any(|v| v.abs() > MAX_VALUE) {
                return Err("a value is too big".into());
            }
            if self.series.len() > 1 && series.name.trim().is_empty() {
                return Err("each series needs a name".into());
            }
        }
        if self
            .series
            .iter()
            .all(|s| s.values.iter().all(Option::is_none))
        {
            return Err("there is no value".into());
        }
        let labels = self.labels.iter().map(Label::text);
        let names = self.series.iter().map(|series| series.name.clone());
        let mut texts = labels
            .chain(names)
            .chain([self.title.clone(), self.unit.clone()]);
        if texts.any(|text| text.chars().count() > MAX_TEXT) {
            return Err(format!("texts must have at most {MAX_TEXT} characters"));
        }
        Ok(())
    }
}

/// A part of a message.
#[derive(Debug, Clone, PartialEq)]
pub enum Part<'a> {
    /// Markdown. Charts that can't be drawn and invalid files stay in it.
    Text(&'a str),
    /// A chart, and the Markdown that describes it.
    Chart(Chart, &'a str),
    /// The path of a file.
    File(&'a str),
}

/// Separates the charts and the files of a message from its text. Blank texts are left out.
pub fn split(markdown: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut start = 0;
    for block in blocks(markdown) {
        let part = match block.kind {
            BlockKind::Chart => Chart::parse(block.content)
                .map(|chart| Part::Chart(chart, &markdown[block.start..block.end])),
            BlockKind::File => file(block.content).map(Part::File),
        };
        if let Ok(part) = part {
            parts.push(Part::Text(&markdown[start..block.start]));
            parts.push(part);
            start = block.end;
        }
    }
    parts.push(Part::Text(&markdown[start..]));
    parts.retain(|part| !matches!(part, Part::Text(text) if text.trim().is_empty()));
    parts
}

/// The path of a file, from what is in its block.
///
/// # Errors
///
/// Why it is not one, for the agent that wrote it.
pub fn file(block: &str) -> Result<&str, String> {
    let path = block.trim();
    if path.is_empty() || path.lines().count() > 1 || path.chars().count() > MAX_PATH {
        return Err("a file block must hold a single path, alone".into());
    }
    Ok(path)
}

/// The name of a file, from its path.
pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Checks that all the charts of a message can be drawn, and its files opened.
///
/// # Errors
///
/// Why one can't.
pub fn check(markdown: &str) -> Result<(), String> {
    blocks(markdown)
        .iter()
        .try_for_each(|block| match block.kind {
            BlockKind::Chart => Chart::parse(block.content).map(drop),
            BlockKind::File => file(block.content).map(drop),
        })
}

/// Positions of a block in a message, and what it holds.
struct Block<'a> {
    start: usize,
    end: usize,
    kind: BlockKind,
    content: &'a str,
}

#[derive(Clone, Copy)]
enum BlockKind {
    Chart,
    File,
}

impl BlockKind {
    fn of(language: &str) -> Option<Self> {
        match language {
            "chart" => Some(Self::Chart),
            "file" => Some(Self::File),
            _ => None,
        }
    }
}

fn blocks(markdown: &str) -> Vec<Block<'_>> {
    let mut blocks = Vec::new();
    // Where the current block starts, where its content does, and what it is.
    let mut open: Option<(usize, usize, Option<BlockKind>)> = None;
    let mut position = 0;
    for line in markdown.split_inclusive('\n') {
        let end = position + line.len();
        if let Some(language) = line.trim().strip_prefix("```") {
            match open {
                None => open = Some((position, end, BlockKind::of(language.trim()))),
                Some((start, content, kind)) if language.is_empty() => {
                    if let Some(kind) = kind {
                        blocks.push(Block {
                            start,
                            end,
                            kind,
                            content: &markdown[content..position],
                        });
                    }
                    open = None;
                }
                Some(_) => {}
            }
        }
        position = end;
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    const VISITS: &str =
        r#"{"type":"bar","title":"Visits","labels":["Mon",2],"series":[{"values":[1,null]}]}"#;

    #[test]
    fn charts_are_separated_from_the_text() {
        let chart = Chart::parse(VISITS).unwrap();
        let block = format!("```chart\n{VISITS}\n```\n");
        let text = format!("Hi\n{block}Bye\n```\ncode\n```");
        assert_eq!(
            split(&text),
            [
                Part::Text("Hi\n"),
                Part::Chart(chart.clone(), &block),
                Part::Text("Bye\n```\ncode\n```"),
            ]
        );
        let two = format!("{block}\n{}", block.trim());
        assert_eq!(
            split(&two),
            [
                Part::Chart(chart.clone(), &block),
                Part::Chart(chart, block.trim()),
            ]
        );
        assert_eq!(check(&two), Ok(()));
    }

    #[test]
    fn files_are_separated_from_the_text() {
        let text = "Here:\n```file\nreports/a b.pdf\n```";
        assert_eq!(
            split(text),
            [Part::Text("Here:\n"), Part::File("reports/a b.pdf")]
        );
        assert_eq!(check(text), Ok(()));
        assert_eq!(file_name("reports/a b.pdf"), "a b.pdf");
        for wrong in ["```file\n\n```", "```file\na.pdf\nb.pdf\n```"] {
            assert_eq!(split(wrong), [Part::Text(wrong)]);
            assert!(check(wrong).is_err());
        }
    }

    #[test]
    fn charts_that_cannot_be_drawn_stay_in_the_text() {
        let wrong = "a\n```chart\n{}\n```\nb";
        assert_eq!(split(wrong), [Part::Text(wrong)]);
        assert!(check(wrong).unwrap_err().contains("type"));
        for text in ["```chart\n{}", "```rust\n```chart\n{}\n```", "chart {}"] {
            assert_eq!(split(text), [Part::Text(text)]);
            assert_eq!(check(text), Ok(()), "{text}");
        }
        assert!(split(" \n").is_empty());
    }

    #[test]
    fn charts_are_checked() {
        let chart = |kind: &str, count: usize, values: &[&str]| {
            let labels = vec!["\"a\""; count].join(",");
            let series: Vec<_> = values
                .iter()
                .enumerate()
                .map(|(i, values)| format!(r#"{{"name":"{i}","values":[{values}]}}"#))
                .collect();
            Chart::parse(&format!(
                r#"{{"type":"{kind}","title":"t","labels":[{labels}],"series":[{}]}}"#,
                series.join(",")
            ))
        };
        assert!(chart("line", 2, &["1,2", "3,-4.5"]).is_ok());
        assert!(chart("bar", 1, &["1"]).is_ok());
        let many = vec!["1"; 60].join(",");
        assert!(chart("line", 60, &[&many, &many, &many]).is_ok());
        for (kind, count, values) in [
            ("pie", 2, vec!["1,2"]),
            ("line", 1, vec!["1"]),
            ("line", 2, vec![]),
            ("line", 2, vec!["1,2"; 5]),
            ("line", 2, vec!["1,2,3"]),
            ("line", 2, vec!["null,null"]),
            ("line", 2, vec!["1,1e19"]),
            ("line", 2, vec!["1,\"2\""]),
            ("bar", 60, vec![&many, &many, &many]),
        ] {
            assert!(chart(kind, count, &values).is_err(), "{kind} {values:?}");
        }
    }
}
