//! What a file of the workspace looks like, read in the background.

use std::sync::Arc;

use client::{Api, Error};
use documents::Pages;
use gpui::{App, AppContext, Image, ImageFormat, Task};
use serde_json::Value;

/// Longest text shown, in bytes. The human can still save the file to read the rest.
const MAX_TEXT: usize = 500_000;
/// Formatting a longer one would take too much time.
const MAX_MARKDOWN: usize = 100_000;

pub enum Preview {
    Text(String),
    Markdown(String),
    /// The sheets of a workbook, or the only table of a file.
    Tables(Vec<Sheet>),
    /// The text of each slide.
    Slides(Vec<String>),
    Pages(Arc<Pages>),
    Image(Arc<Image>),
}

pub struct Sheet {
    pub name: String,
    pub rows: Arc<Vec<Vec<String>>>,
}

/// Why a file can't be shown.
#[derive(Debug)]
pub enum PreviewError {
    Api(Error),
    /// It is damaged, protected, too big or something else than its name says.
    Unreadable,
}

/// How to show a file.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Markdown,
    Csv,
    Excel,
    Word,
    PowerPoint,
    Pdf,
    Image(ImageFormat),
}

impl Kind {
    fn of(path: &str) -> Option<Self> {
        let (_, extension) = chart::file_name(path).rsplit_once('.')?;
        Some(match extension.to_lowercase().as_str() {
            "txt" | "log" | "typ" | "json" | "yaml" | "yml" | "toml" | "xml" | "html" | "css"
            | "js" | "ts" | "py" | "rs" | "sh" | "sql" => Self::Text,
            "md" => Self::Markdown,
            "csv" | "tsv" => Self::Csv,
            "xlsx" => Self::Excel,
            "docx" => Self::Word,
            "pptx" => Self::PowerPoint,
            "pdf" => Self::Pdf,
            "png" => Self::Image(ImageFormat::Png),
            "jpg" | "jpeg" => Self::Image(ImageFormat::Jpeg),
            "webp" => Self::Image(ImageFormat::Webp),
            "gif" => Self::Image(ImageFormat::Gif),
            _ => return None,
        })
    }
}

/// Whether the app knows how to show this file.
pub fn is_previewable(path: &str) -> bool {
    Kind::of(path).is_some()
}

/// Reads a file of the workspace, to show it.
pub fn preview(api: &Arc<dyn Api>, path: &str, cx: &App) -> Task<Result<Preview, PreviewError>> {
    let (api, path) = (Arc::clone(api), path.to_owned());
    cx.background_spawn(async move {
        let kind = Kind::of(&path).ok_or(PreviewError::Unreadable)?;
        let content = api.file(&path).map_err(PreviewError::Api)?;
        read(kind, &path, content).ok_or(PreviewError::Unreadable)
    })
}

fn read(kind: Kind, path: &str, content: Vec<u8>) -> Option<Preview> {
    Some(match kind {
        Kind::Text => Preview::Text(shortened(documents::decode(&content)?)),
        Kind::Markdown => match documents::decode(&content)? {
            text if text.len() > MAX_MARKDOWN => Preview::Text(shortened(text)),
            text => Preview::Markdown(text),
        },
        Kind::Csv => {
            let rows = documents::csv(&documents::decode(&content)?).into_iter();
            let rows = rows.map(|row| row.iter().map(|cell| on_one_line(cell)).collect());
            Preview::Tables(vec![Sheet {
                name: chart::file_name(path).to_owned(),
                rows: Arc::new(rows.collect()),
            }])
        }
        Kind::Excel => {
            let sheets = documents::sheets(&content).ok()?.into_iter();
            let sheets = sheets.map(|name| {
                let rows = documents::table(&content, &name).ok()?.into_iter();
                let rows = rows.map(|row| row.iter().map(shown).collect());
                Some(Sheet {
                    name,
                    rows: Arc::new(rows.collect()),
                })
            });
            Preview::Tables(sheets.collect::<Option<_>>()?)
        }
        Kind::Word => Preview::Text(shortened(documents::docx(&content).ok()?)),
        Kind::PowerPoint => Preview::Slides(documents::pptx(&content).ok()?),
        Kind::Pdf => Preview::Pages(Arc::new(Pages::open(content).ok()?)),
        Kind::Image(format) => Preview::Image(Arc::new(Image::from_bytes(format, content))),
    })
}

fn shortened(mut text: String) -> String {
    if text.len() > MAX_TEXT {
        text.truncate(text.floor_char_boundary(MAX_TEXT));
        text.push_str("\n…");
    }
    text
}

/// What a cell of a workbook says.
fn shown(cell: &Value) -> String {
    match cell {
        Value::Null => String::new(),
        Value::String(text) => on_one_line(text),
        Value::Number(number) => match number.as_f64() {
            // Without the zero of 800.0.
            Some(number) => number.to_string(),
            None => number.to_string(),
        },
        other => other.to_string(),
    }
}

fn on_one_line(text: &str) -> String {
    match text.contains(['\n', '\r', '\t']) {
        true => text.split_whitespace().collect::<Vec<_>>().join(" "),
        false => text.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_shown_according_to_their_name() {
        assert_eq!(Kind::of("a/b.c.PDF"), Some(Kind::Pdf));
        for path in ["a.zip", "a.d/pdf", "pdf", ".png/a"] {
            assert!(!is_previewable(path), "{path}");
        }
    }

    #[test]
    fn tables_hold_one_line_by_cell() {
        let content = b"Th\xe9;\"1\n2\"\r\n".to_vec();
        let Some(Preview::Tables(sheets)) = read(Kind::Csv, "a/b.csv", content) else {
            panic!("not a table");
        };
        assert_eq!(sheets[0].name, "b.csv");
        assert_eq!(*sheets[0].rows, [["Thé", "1 2"]]);
        assert_eq!(shown(&serde_json::json!(800.0)), "800");
        assert_eq!(shown(&serde_json::json!(12.5)), "12.5");
    }

    #[test]
    fn long_texts_are_shortened() {
        let shown = |kind, text: String| read(kind, "a", text.into_bytes()).unwrap();
        let Preview::Text(text) = shown(Kind::Text, "é".repeat(MAX_TEXT)) else {
            panic!("not a text");
        };
        assert_eq!(text.len(), MAX_TEXT + "\n…".len());
        assert!(matches!(
            shown(Kind::Markdown, "a".repeat(MAX_MARKDOWN + 1)),
            Preview::Text(_)
        ));
        assert!(matches!(
            shown(Kind::Markdown, "a".into()),
            Preview::Markdown(_)
        ));
    }

    #[test]
    fn other_contents_are_not_shown() {
        for kind in [
            Kind::Text,
            Kind::Csv,
            Kind::Excel,
            Kind::Word,
            Kind::PowerPoint,
            Kind::Pdf,
        ] {
            assert!(
                read(kind, "a", b"\0\x01\xff".to_vec()).is_none(),
                "{kind:?}"
            );
        }
    }
}
