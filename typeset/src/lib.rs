//! Turns [Typst](https://typst.app) documents into PDF files, or into images to look at.
//!
//! Everything comes from the [`Files`] given: neither the network, nor the rest of the
//! computer can be reached. A document that never ends is given up.

#![warn(missing_docs)]

mod world;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use typst::World;
use typst::comemo;
use typst::diag::{SourceDiagnostic, Warned};
use typst::layout::{Abs, Frame, FrameItem};
use typst::syntax::DiagSpan;
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;
use typst_render::RenderOptions;

use world::Sources;

/// Longest time to make a document, waiting for the previous one included.
const TIMEOUT: Duration = Duration::from_secs(60);
/// How often to look whether the previous document is done.
const PAUSE: Duration = Duration::from_millis(50);
/// Nested content needs a lot of stack, and some systems give little.
const STACK: usize = 64 * 1024 * 1024;
/// Most problems told at once: the first ones often explain the others.
const MAX_PROBLEMS: usize = 8;

/// Size of images: small texts must stay readable, but each pixel is billed by the
/// provider of the model that looks at them.
const PIXELS_PER_POINT: f64 = 1.5;
/// Distance between two texts of the same line, at most, in points.
const SAME_LINE: f64 = 2.0;

/// The fonts that are always there.
pub const FONTS: [&str; 3] = [
    "Libertinus Serif",
    "New Computer Modern",
    "DejaVu Sans Mono",
];

/// Where documents find what they need.
pub trait Files: Send + Sync {
    /// The content of a file, whose path has no leading slash.
    ///
    /// # Errors
    ///
    /// Why it can't be read, for whoever writes the document.
    fn read(&self, path: &str) -> Result<Vec<u8>, String>;

    /// The content of the font files to add to [`FONTS`].
    fn fonts(&self) -> Vec<Vec<u8>>;
}

/// A document that is ready to be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pdf {
    /// The file.
    pub content: Vec<u8>,
    /// How many pages it has.
    pub pages: usize,
    /// What may not be as expected.
    pub warnings: Vec<String>,
}

/// A document, as someone would see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// All it says, page after page.
    pub text: String,
    /// Its first pages, as PNG images.
    pub pages: Vec<Vec<u8>>,
    /// How many pages are not shown.
    pub omitted: usize,
}

/// Makes a PDF from the document at this path.
///
/// # Errors
///
/// What to correct in the document, and where.
pub fn pdf(files: Arc<dyn Files>, path: &str) -> Result<Pdf, String> {
    within(TIMEOUT, files, path, make)
}

/// Shows the document at this path: all its text, and images of the first pages.
///
/// # Errors
///
/// What to correct in the document, and where.
pub fn preview(files: Arc<dyn Files>, path: &str, max_pages: usize) -> Result<Preview, String> {
    within(TIMEOUT, files, path, move |sources| {
        show(&compile(sources)?.0, max_pages)
    })
}

/// Whether a document is being made. There is only one at a time: those that never end
/// can't be stopped, so they must not add up.
static IS_BUSY: AtomicBool = AtomicBool::new(false);

/// Held while a document is being made.
struct Turn;

impl Turn {
    fn wait(until: Instant) -> Option<Self> {
        while IS_BUSY.swap(true, Ordering::AcqRel) {
            if Instant::now() >= until {
                return None;
            }
            thread::sleep(PAUSE);
        }
        Some(Self)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        IS_BUSY.store(false, Ordering::Release);
    }
}

fn within<T: Send + 'static>(
    timeout: Duration,
    files: Arc<dyn Files>,
    path: &str,
    make: impl FnOnce(&Sources) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let until = Instant::now() + timeout;
    let Some(turn) = Turn::wait(until) else {
        return Err(
            "another document is still being made: try again later. If this lasts, \
                    the human has to restart the server"
                .into(),
        );
    };
    let sources = Sources::new(files, path)?;
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("typeset".into())
        .stack_size(STACK)
        .spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| make(&sources)));
            // Documents are rarely made again as they were.
            comemo::evict(0);
            drop(turn);
            let failed = |_| Err("the compiler failed: write the document differently".into());
            // Nobody listens if it took too long.
            let _ = sender.send(result.unwrap_or_else(failed));
        })
        .map_err(|error| error.to_string())?;
    let left = until.saturating_duration_since(Instant::now());
    receiver.recv_timeout(left).map_err(|_| {
        format!(
            "this takes more than {} seconds: look for a loop that never ends, or simplify \
             the document",
            timeout.as_secs()
        )
    })?
}

/// Returns the document and its warnings.
fn compile(sources: &Sources) -> Result<(PagedDocument, Vec<String>), String> {
    let Warned { output, warnings } = typst::compile::<PagedDocument>(sources);
    let document = output.map_err(|errors| explain(sources, &errors).join("\n"))?;
    Ok((document, explain(sources, &warnings)))
}

fn make(sources: &Sources) -> Result<Pdf, String> {
    let (document, warnings) = compile(sources)?;
    let content = typst_pdf::pdf(&document, &PdfOptions::default())
        .map_err(|errors| explain(sources, &errors).join("\n"))?;
    Ok(Pdf {
        content,
        pages: document.pages().len(),
        warnings,
    })
}

fn show(document: &PagedDocument, max_pages: usize) -> Result<Preview, String> {
    let options = RenderOptions {
        pixel_per_pt: PIXELS_PER_POINT.into(),
        ..RenderOptions::default()
    };
    let shown = document.pages().iter().take(max_pages);
    let pages = shown
        .map(|page| typst_render::render(page, &options).encode_png())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    let texts: Vec<_> = document
        .pages()
        .iter()
        .map(|page| {
            let (mut text, mut line) = (String::new(), None);
            write(&page.frame, Abs::zero(), &mut line, &mut text);
            text
        })
        .collect();
    Ok(Preview {
        text: texts.join("\n\n"),
        omitted: document.pages().len() - pages.len(),
        pages,
    })
}

/// Adds the texts of a frame placed at this height. `line` is the height of the last one.
fn write(frame: &Frame, top: Abs, line: &mut Option<Abs>, text: &mut String) {
    for (position, item) in frame.items() {
        let height = top + position.y;
        match item {
            FrameItem::Group(group) => write(&group.frame, height, line, text),
            FrameItem::Text(run) => {
                if let Some(last) = *line {
                    let is_same = (last - height).abs() <= Abs::pt(SAME_LINE);
                    text.push(if is_same { ' ' } else { '\n' });
                }
                *line = Some(height);
                text.push_str(&run.text);
            }
            _ => {}
        }
    }
}

fn explain(sources: &Sources, problems: &[SourceDiagnostic]) -> Vec<String> {
    let told = problems.iter().take(MAX_PROBLEMS);
    told.map(|problem| describe(sources, problem)).collect()
}

/// Such as `report.typ:3:5: unknown variable: total (hint: …)`.
fn describe(sources: &Sources, problem: &SourceDiagnostic) -> String {
    let mut text = match position(sources, &problem.span) {
        Some(position) => format!("{position}: {}", problem.message),
        None => problem.message.to_string(),
    };
    for hint in &problem.hints {
        text.push_str(&format!(" (hint: {})", hint.v));
    }
    text
}

fn position(sources: &Sources, span: &DiagSpan) -> Option<String> {
    use typst::WorldExt;

    let id = span.id()?;
    let range = sources.range(*span)?;
    let path = id.vpath().get_without_slash();
    let source = sources.source(id).ok()?;
    let (line, column) = source.lines().byte_to_line_column(range.start)?;
    Some(format!("{path}:{}:{}", line + 1, column + 1))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    struct Fake(HashMap<&'static str, Vec<u8>>);

    impl Files for Fake {
        fn read(&self, path: &str) -> Result<Vec<u8>, String> {
            let content = self.0.get(path).cloned();
            content.ok_or_else(|| "it does not exist".into())
        }

        fn fonts(&self) -> Vec<Vec<u8>> {
            vec![b"not a font".to_vec()]
        }
    }

    fn files<const N: usize>(files: [(&'static str, &str); N]) -> Arc<dyn Files> {
        let files = files.map(|(path, content)| (path, content.as_bytes().to_vec()));
        Arc::new(Fake(files.into()))
    }

    #[test]
    fn a_document_uses_its_template_and_its_data() {
        let files = files([
            (
                "work/report.typ",
                "#import \"/template.typ\": report\n#show: report\n\
                 #for (name, amount) in csv(\"sales.csv\") [- #name : #amount €]\n\
                 #pagebreak()\nTotal, le #datetime.today().display()",
            ),
            (
                "template.typ",
                "#let report(body) = { set page(\"a5\"); body }",
            ),
            ("work/sales.csv", "Café,1200\nThé,800"),
        ]);
        let made = pdf(files, "work/report.typ").unwrap();
        assert!(made.content.starts_with(b"%PDF-"));
        assert_eq!((made.pages, made.warnings), (2, vec![]));
    }

    #[test]
    fn a_document_is_shown_as_text_and_images() {
        let text = "#table(columns: 2, [Tea], [*800*])\n#pagebreak()\nLast page";
        let shown = preview(files([("a.typ", text)]), "a.typ", 1).unwrap();
        assert_eq!(shown.text, "Tea 800\n\nLast page");
        assert_eq!((shown.pages.len(), shown.omitted), (1, 1));
        assert!(shown.pages[0].starts_with(b"\x89PNG"));
    }

    #[test]
    fn problems_say_where_they_are() {
        let error = |text| pdf(files([("a.typ", text)]), "a.typ").unwrap_err();
        assert!(error("Hi\n #total").starts_with("a.typ:2:3: unknown variable: total"));
        assert!(error("#image(\"logo.png\")").contains("logo.png: it does not exist"));
        let error = error("#import \"@preview/cetz:0.4.0\"");
        assert!(error.contains("packages can't be used"), "{error}");
        let error = pdf(files([]), "b.typ").unwrap_err();
        assert!(error.contains("b.typ: it does not exist"), "{error}");
    }

    #[test]
    fn a_document_that_takes_too_long_is_given_up() {
        struct Slow;

        impl Files for Slow {
            fn read(&self, _: &str) -> Result<Vec<u8>, String> {
                thread::sleep(Duration::from_millis(500));
                Ok(b"Hi".to_vec())
            }

            fn fonts(&self) -> Vec<Vec<u8>> {
                Vec::new()
            }
        }

        let brief = Duration::from_millis(100);
        let try_it = || within(brief, Arc::new(Slow), "a.typ", make).unwrap_err();
        // The other tests also take turns.
        while !try_it().contains("a loop that never ends") {}
        assert!(try_it().contains("another document"));
        // It ended after all.
        assert_eq!(pdf(Arc::new(Slow), "a.typ").unwrap().pages, 1);
    }

    #[test]
    fn an_unknown_font_is_only_a_warning() {
        let text = "#set text(font: \"Comic Sans MS\")\nHi";
        let made = pdf(files([("a.typ", text)]), "a.typ").unwrap();
        assert!(made.warnings[0].contains("unknown font"), "{made:?}");
        for font in FONTS {
            let text = format!("#set text(font: \"{font}\")\nHi");
            let made = pdf(files([("a.typ", &text)]), "a.typ").unwrap();
            assert_eq!(made.warnings, [""; 0]);
        }
    }
}
