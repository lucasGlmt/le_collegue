//! Turns HTML into text.
//!
//! Pages may be malicious: tags are handled one after the other, in a time
//! proportional to the size of the page. Building the tree of a page, as
//! browsers do, can take hours on one made for that.

use html5gum::emitters::default::DefaultEmitter;
use html5gum::{Token, Tokenizer};
use url::Url;

/// Longer links are left out.
const MAX_LINK: usize = 200;

/// Turns a page into text, keeping its titles, lists and links. `url` is the
/// address of the page, to complete its links.
///
/// If the page tells which part is the main one, menus and so on are left out.
pub(crate) fn to_text(html: &str, url: &Url) -> String {
    // Otherwise, scripts would be read as HTML.
    let mut emitter = DefaultEmitter::default();
    emitter.naively_switch_states(true);

    let mut text = Text::default();
    let mut hidden: Option<Vec<u8>> = None;
    let mut link = None;
    let mut title_end = 0;

    for Ok(token) in Tokenizer::new_with_emitter(html, emitter) {
        match token {
            Token::EndTag(tag) if hidden.as_ref().is_some_and(|name| *name == **tag.name) => {
                hidden = None;
            }
            _ if hidden.is_some() => {}
            Token::String(string) => text.push(&String::from_utf8_lossy(&string)),
            Token::StartTag(tag) => match tag.name.as_slice() {
                b"script" | b"style" | b"noscript" | b"iframe" | b"template" | b"svg" => {
                    if !tag.self_closing {
                        hidden = Some(tag.name.to_vec());
                    }
                }
                b"a" => {
                    link = tag
                        .attributes
                        .get(b"href".as_slice())
                        .and_then(|href| absolute(&String::from_utf8_lossy(href), url))
                        .map(|link| (link, text.output.len()));
                }
                b"main" => {
                    text.output.truncate(title_end);
                    text.new_line(2);
                    link = None;
                }
                b"pre" => {
                    text.new_line(2);
                    text.preformatted = true;
                }
                name => text.start(name),
            },
            Token::EndTag(tag) => match tag.name.as_slice() {
                b"a" => {
                    // Links without any text are mostly icons.
                    if let Some((link, start)) = link.take()
                        && text.output.len() > start
                    {
                        text.output.push_str(&format!(" ({link})"));
                    }
                }
                b"main" => break,
                b"title" => {
                    title_end = text.output.len();
                    text.new_line(2);
                }
                b"pre" => {
                    text.preformatted = false;
                    text.new_line(2);
                }
                name => text.end(name),
            },
            _ => {}
        }
    }
    text.output.trim_end().to_owned()
}

/// Completes a link. `None` if it leads to the same page, or not to a page.
fn absolute(href: &str, page: &Url) -> Option<Url> {
    if href.trim_start().starts_with('#') {
        return None;
    }
    let link = page.join(href).ok()?;
    let is_page = matches!(link.scheme(), "http" | "https");
    (is_page && link.as_str().len() <= MAX_LINK).then_some(link)
}

#[derive(Default)]
struct Text {
    output: String,
    /// Whether a space is due before the next word.
    space: bool,
    /// Line breaks due before the next word.
    lines: usize,
    /// What to write before the next word, such as the dash of a list.
    prefix: &'static str,
    preformatted: bool,
}

impl Text {
    fn start(&mut self, tag: &[u8]) {
        let (lines, prefix) = match tag {
            b"h1" | b"title" => (2, "# "),
            b"h2" => (2, "## "),
            b"h3" | b"h4" | b"h5" | b"h6" => (2, "### "),
            b"li" => (1, "- "),
            _ => return self.end(tag),
        };
        self.new_line(lines);
        self.prefix = prefix;
    }

    fn end(&mut self, tag: &[u8]) {
        match tag {
            b"p" | b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6" | b"title" | b"table" | b"ul"
            | b"ol" | b"blockquote" | b"section" | b"article" => self.new_line(2),
            b"br" | b"div" | b"li" | b"tr" | b"dt" | b"dd" | b"hr" | b"header" | b"footer"
            | b"nav" | b"aside" | b"form" | b"option" | b"figcaption" => self.new_line(1),
            b"td" | b"th" | b"button" | b"label" => self.space = true,
            _ => {}
        }
    }

    fn new_line(&mut self, count: usize) {
        self.lines = self.lines.max(count);
        self.space = false;
        self.prefix = "";
    }

    fn push(&mut self, string: &str) {
        if self.preformatted {
            if !string.is_empty() {
                self.begin();
                self.output.push_str(string);
            }
            return;
        }

        for (i, word) in string.split_whitespace().enumerate() {
            self.space |= i > 0 || string.starts_with(char::is_whitespace);
            self.begin();
            self.output.push_str(word);
        }
        self.space |= string.ends_with(char::is_whitespace);
    }

    /// Writes what is due before a word.
    fn begin(&mut self) {
        if !self.output.is_empty() {
            if self.lines > 0 {
                self.output.extend(std::iter::repeat_n('\n', self.lines));
            } else if self.space {
                self.output.push(' ');
            }
        }
        self.output.push_str(self.prefix);
        self.lines = 0;
        self.space = false;
        self.prefix = "";
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn text(html: &str) -> String {
        to_text(html, &Url::parse("https://a.com/news/today").unwrap())
    }

    #[test]
    fn structure_is_kept() {
        assert_eq!(
            text(
                "<!doctype html><html><head><title>News</title></head><body>\n\
                 <h1>To<b>day</b></h1>\n<p>It   <i>rains</i>,\n again.</p><!-- no -->\
                 <ul>\n <li>One</li>\n <li>Two &amp; three</li></ul>\
                 <table><tr><td>a</td><td>b</td></tr><tr><td>c</td></tr></table>x<br>y"
            ),
            "# News\n\n# Today\n\nIt rains, again.\n\n- One\n- Two & three\n\na b\nc\n\nx\ny"
        );
        assert_eq!(text("<pre>a  b\n  c</pre>d"), "a  b\n  c\n\nd");
        assert_eq!(text(""), "");
    }

    #[test]
    fn links_are_complete() {
        assert_eq!(
            text("<a href='/x?a=1&amp;b'>X</a>."),
            "X (https://a.com/x?a=1&b)."
        );
        assert_eq!(text("<a href='y'>Y</a>"), "Y (https://a.com/news/y)");
        for html in [
            "<a href='#top'>T</a>",
            "<a href='javascript:evil()'>T</a>",
            "<a>T</a>",
            "T<a href='/icon'></a>",
        ] {
            assert_eq!(text(html), "T", "{html}");
        }
    }

    #[test]
    fn only_the_main_part_is_kept() {
        assert_eq!(
            text(
                "<title>News</title><nav><a href='/'>Menu</nav><main><p>It rains.</p></main>\
                 <footer>Legal</footer>"
            ),
            "# News\n\nIt rains."
        );
    }

    #[test]
    fn code_is_not_text() {
        assert_eq!(
            text(
                "a<script>if (1 < 2) { '<p>evil</p>' }</script><style>p{}</style>\
                 <svg><title>icon</title></svg><svg/><noscript><p>no</p></noscript>b"
            ),
            "ab"
        );
    }

    #[test]
    fn malicious_pages_are_read_quickly() {
        let start = Instant::now();
        for pattern in [
            "<div>",
            "<a href=x>",
            "<a href=x>x</a>",
            "<",
            "<b",
            "<!--",
            "&",
            "<svg>",
        ] {
            text(&pattern.repeat(1_000_000 / pattern.len()));
        }
        assert!(start.elapsed() < Duration::from_secs(20));
    }
}
