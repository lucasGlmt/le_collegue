//! Turns Markdown into what Telegram shows: a text, and which parts of it are bold,
//! links... Unlike a text with tags, nothing has to be escaped.

use markdown::mdast::{List, Node, Table};
use markdown::{Constructs, ParseOptions};
use serde::Serialize;

/// Indentation of what is in a list.
const INDENT: &str = "    ";

/// How a part of a text is shown. Positions are in UTF-16 units.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Entity {
    #[serde(rename = "type")]
    kind: &'static str,
    offset: usize,
    length: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

/// A text, and how to show it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Rich {
    pub(crate) text: String,
    pub(crate) entities: Vec<Entity>,
}

impl Rich {
    /// Shows a text as it is.
    pub(crate) fn plain(text: &str) -> Self {
        Self {
            text: text.into(),
            entities: Vec::new(),
        }
    }

    /// Reads Markdown as people write it in a chat: lines stay apart.
    pub(crate) fn markdown(text: &str) -> Self {
        let options = ParseOptions {
            constructs: Constructs {
                // Rarely meant, and would lose or change what is written.
                code_indented: false,
                definition: false,
                gfm_footnote_definition: false,
                gfm_label_start_footnote: false,
                heading_setext: false,
                html_flow: false,
                html_text: false,
                ..Constructs::gfm()
            },
            gfm_strikethrough_single_tilde: false,
            ..ParseOptions::gfm()
        };
        // This only fails with extensions that are not used.
        let Ok(Node::Root(root)) = markdown::to_mdast(text, &options) else {
            return Self::plain(text);
        };
        let mut writer = Writer::default();
        // A list or a table would not line up after the name of its author.
        if !matches!(
            root.children.first(),
            None | Some(Node::Paragraph(_) | Node::Heading(_))
        ) {
            writer.push("\n");
        }
        writer.blocks(&root.children);
        writer.rich
    }

    /// Puts this text at the end of `whole`, which repeats it.
    pub(crate) fn within(mut self, whole: &str) -> Self {
        let Some(before) = whole.strip_suffix(self.text.as_str()) else {
            return Self::plain(whole);
        };
        let shift = utf16_len(before);
        for entity in &mut self.entities {
            entity.offset += shift;
        }
        self.text = whole.into();
        self
    }

    /// Cuts it in parts of at most `max` UTF-16 units, without the blank ones.
    pub(crate) fn parts(&self, max: usize) -> Vec<Self> {
        let mut parts = Vec::new();
        let mut start = 0;
        let mut part = String::new();
        let mut len = 0;
        for c in self.text.chars() {
            if len + c.len_utf16() > max {
                parts.push(self.part(start, len, std::mem::take(&mut part)));
                start += len;
                len = 0;
            }
            len += c.len_utf16();
            part.push(c);
        }
        parts.push(self.part(start, len, part));
        parts.retain(|part| !part.text.trim().is_empty());
        parts
    }

    fn part(&self, start: usize, len: usize, text: String) -> Self {
        let clip = |entity: &Entity| {
            let from = entity.offset.max(start);
            let to = (entity.offset + entity.length).min(start + len);
            (from < to).then(|| Entity {
                offset: from - start,
                length: to - from,
                ..entity.clone()
            })
        };
        Self {
            text,
            entities: self.entities.iter().filter_map(clip).collect(),
        }
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The last line with something on it: lists may end with blank ones.
fn end_line(node: &Node) -> usize {
    match node.children().and_then(|children| children.last()) {
        Some(last) => end_line(last),
        None => node.position().map_or(0, |position| position.end.line),
    }
}

#[derive(Default)]
struct Writer {
    rich: Rich,
    /// Of `rich.text`, in UTF-16 units.
    len: usize,
    /// Starts each new line.
    indent: String,
    is_quoted: bool,
}

impl Writer {
    fn push_raw(&mut self, text: &str) {
        self.rich.text.push_str(text);
        self.len += utf16_len(text);
    }

    fn push(&mut self, text: &str) {
        let text = text.replace('\n', &format!("\n{}", self.indent));
        self.push_raw(&text);
    }

    /// Shows what `write` adds in this way.
    fn mark(&mut self, kind: &'static str, url: Option<String>, write: impl FnOnce(&mut Self)) {
        let offset = self.len;
        let index = self.rich.entities.len();
        write(self);
        let length = self.len - offset;
        if length > 0 {
            let entity = Entity {
                kind,
                offset,
                length,
                url,
            };
            // Before those that it contains.
            self.rich.entities.insert(index, entity);
        }
    }

    /// Writes blocks with the same blank lines between them as in the source.
    fn blocks(&mut self, nodes: &[Node]) {
        let mut last_line = None;
        for node in nodes {
            let position = node.position();
            if let Some(last) = last_line {
                let next = position.map_or(last, |position| position.start.line);
                self.push(if next > last + 1 { "\n\n" } else { "\n" });
            }
            self.node(node);
            last_line = Some(end_line(node));
        }
    }

    fn inline(&mut self, nodes: &[Node]) {
        for node in nodes {
            self.node(node);
        }
    }

    fn node(&mut self, node: &Node) {
        match node {
            Node::Text(text) => self.push(&text.value),
            Node::Break(_) => self.push("\n"),
            Node::Paragraph(paragraph) => self.inline(&paragraph.children),
            Node::Heading(heading) => self.mark("bold", None, |to| to.inline(&heading.children)),
            Node::Strong(strong) => self.mark("bold", None, |to| to.inline(&strong.children)),
            Node::Emphasis(text) => self.mark("italic", None, |to| to.inline(&text.children)),
            Node::Delete(text) => {
                self.mark("strikethrough", None, |to| to.inline(&text.children));
            }
            Node::InlineCode(code) => self.mark("code", None, |to| to.push_raw(&code.value)),
            Node::Code(code) => self.mark("pre", None, |to| to.push_raw(&code.value)),
            Node::Blockquote(quote) if self.is_quoted => self.blocks(&quote.children),
            Node::Blockquote(quote) => {
                self.is_quoted = true;
                self.mark("blockquote", None, |to| to.blocks(&quote.children));
                self.is_quoted = false;
            }
            Node::Link(link) => self.link(&link.url, |to| to.inline(&link.children)),
            Node::Image(image) => self.link(&image.url, |to| to.push(&image.alt)),
            Node::ThematicBreak(_) => self.push("———"),
            Node::List(list) => self.list(list),
            Node::Table(table) => self.table(table),
            // The others need extensions, or are read with their parent.
            _ => {
                if let Some(children) = node.children() {
                    self.inline(children);
                }
            }
        }
    }

    fn link(&mut self, url: &str, write: impl FnOnce(&mut Self)) {
        let start = self.rich.text.len();
        let is_web = url.starts_with("https://") || url.starts_with("http://");
        if is_web {
            self.mark("text_link", Some(url.into()), write);
        } else {
            write(self);
        }
        let label = &self.rich.text[start..];
        if label.is_empty() {
            self.push_raw(url);
        } else if !is_web && !url.ends_with(label) {
            // Telegram can't open it.
            self.push_raw(&format!(" ({url})"));
        }
    }

    fn list(&mut self, list: &List) {
        let mut number = list.start.unwrap_or(1);
        let mut last_line = None;
        for item in &list.children {
            let Node::ListItem(content) = item else {
                continue;
            };
            let position = item.position();
            if let Some(last) = last_line {
                let next = position.map_or(last, |position| position.start.line);
                self.push(if next > last + 1 { "\n\n" } else { "\n" });
            }
            last_line = Some(end_line(item));
            match content.checked {
                Some(true) => self.push("☑ "),
                Some(false) => self.push("☐ "),
                None if list.ordered => self.push(&format!("{number}. ")),
                None => self.push("• "),
            }
            number = number.saturating_add(1);

            let indent = self.indent.len();
            self.indent.push_str(INDENT);
            self.blocks(&content.children);
            self.indent.truncate(indent);
        }
    }

    /// Telegram has no tables.
    fn table(&mut self, table: &Table) {
        for (i, row) in table.children.iter().enumerate() {
            if i > 0 {
                self.push("\n");
            }
            let write = |to: &mut Self| {
                for (i, cell) in row.children().into_iter().flatten().enumerate() {
                    if i > 0 {
                        to.push(" | ");
                    }
                    to.inline(cell.children().map_or(&[], Vec::as_slice));
                }
            };
            if i == 0 {
                self.mark("bold", None, write);
            } else {
                write(self);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text, and what is shown in a special way.
    fn read(rich: &Rich) -> (String, Vec<(&'static str, String)>) {
        let units: Vec<u16> = rich.text.encode_utf16().collect();
        let marked = |entity: &Entity| {
            let part = &units[entity.offset..entity.offset + entity.length];
            let mut part = String::from_utf16(part).unwrap();
            if let Some(url) = &entity.url {
                part = format!("{part} -> {url}");
            }
            (entity.kind, part)
        };
        let marked = rich.entities.iter().map(marked).collect();
        (rich.text.clone(), marked)
    }

    fn check(markdown: &str, text: &str, marked: &[(&str, &str)]) {
        let (found, found_marked) = read(&Rich::markdown(markdown));
        assert_eq!(found, text, "{markdown:?}");
        let found: Vec<_> = found_marked.iter().map(|(k, t)| (*k, t.as_str())).collect();
        assert_eq!(found, marked, "{markdown:?}");
    }

    #[test]
    fn common_styles_are_shown() {
        check(
            "📩 **Nouveau *mail***\nDe : `Paul`\n\n~~non~~",
            "📩 Nouveau mail\nDe : Paul\n\nnon",
            &[
                ("bold", "Nouveau mail"),
                ("italic", "mail"),
                ("code", "Paul"),
                ("strikethrough", "non"),
            ],
        );
        check("# Titre\nSuite", "Titre\nSuite", &[("bold", "Titre")]);
        check(
            "Voir :\n```rust\nlet a = *b*;\n```",
            "Voir :\nlet a = *b*;",
            &[("pre", "let a = *b*;")],
        );
        check("> a\n> > b", "\na\nb", &[("blockquote", "a\nb")]);
        check("a\n\n---\n\nb", "a\n\n———\n\nb", &[]);
    }

    #[test]
    fn links_are_shown() {
        check(
            "[Le **site**](https://a.fr/x?y=1)",
            "Le site",
            &[
                ("text_link", "Le site -> https://a.fr/x?y=1"),
                ("bold", "site"),
            ],
        );
        check("[ici](file:///etc)", "ici (file:///etc)", &[]);
        check("paul@a.fr", "paul@a.fr", &[]);
        check("![](https://a.fr/i.png)", "https://a.fr/i.png", &[]);
    }

    #[test]
    fn lists_and_tables_are_readable() {
        check(
            "À faire :\n- un\n- deux\n  suite\n  1. a\n  2. b\n\n- [x] fait",
            "À faire :\n• un\n• deux\n    suite\n    1. a\n    2. b\n\n☑ fait",
            &[],
        );
        check("3. c\n4. d", "\n3. c\n4. d", &[]);
        check(
            "| A | B |\n|---|---|\n| 1 | **2** |",
            "\nA | B\n1 | 2",
            &[("bold", "A | B"), ("bold", "2")],
        );
    }

    #[test]
    fn other_texts_do_not_change() {
        for text in [
            "",
            "snake_case_name, 2 * 3 * 4, ~5 à ~6 €, #1, a < b > c",
            "<b>pas gras</b>",
            "• puce ;\n• autre.",
        ] {
            assert_eq!(Rich::markdown(text), Rich::plain(text));
        }
    }

    #[test]
    fn nothing_is_lost() {
        for text in ["[a]: https://a.fr", "[a][b] [^1]", "[^1]: note"] {
            assert_eq!(Rich::markdown(text).text, text);
        }
    }

    #[test]
    fn styles_follow_the_text() {
        let rich = Rich::markdown("**é🦀b** c").within("Ada 🦀 : é🦀b c");
        assert_eq!(read(&rich).1, [("bold", "é🦀b".into())]);
        let other = Rich::markdown("**a**").within("b");
        assert_eq!(other, Rich::plain("b"));

        // Even when it is cut.
        let rich = Rich::markdown("xx**é🦀b**");
        let parts = rich.parts(4);
        let parts: Vec<_> = parts.iter().map(read).collect();
        assert_eq!(parts[0], ("xxé".into(), vec![("bold", "é".into())]));
        assert_eq!(parts[1], ("🦀b".into(), vec![("bold", "🦀b".into())]));
    }

    #[test]
    fn long_texts_are_cut() {
        let parts = |text: &str, max| -> Vec<_> {
            let parts = Rich::plain(text).parts(max);
            parts.into_iter().map(|part| part.text).collect()
        };
        assert_eq!(parts("court", 10), ["court"]);
        assert!(parts("  ", 10).is_empty());
        let long = "é🦀".repeat(3000);
        let parts = parts(&long, 4096);
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|part| utf16_len(part) <= 4096));
        assert_eq!(parts.concat(), long);
    }
}
