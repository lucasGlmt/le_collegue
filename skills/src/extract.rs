//! What documents made by other programs say.

use std::io::{Cursor, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use engine::BoxError;
use quick_xml::Reader;
use quick_xml::events::Event;

/// Longest text of a Word document, in bytes, once decompressed.
const MAX_XML: u64 = 50 * 1024 * 1024;

pub(crate) fn has_extension(path: &Path, expected: &str) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(expected))
}

/// The text of a PDF, without its layout.
///
/// # Errors
///
/// If it is damaged, protected, or only made of images.
pub(crate) fn pdf(content: &[u8]) -> Result<String, BoxError> {
    // The library may panic on unusual files.
    let read = catch_unwind(AssertUnwindSafe(|| {
        pdf_extract::extract_text_from_mem(content)
    }));
    let text = match read {
        Ok(Ok(text)) => text,
        Ok(Err(error)) => return Err(format!("this PDF can't be read: {error}").into()),
        Err(_) => return Err("this PDF can't be read".into()),
    };
    if text.trim().is_empty() {
        return Err("this PDF holds no text: it may be a scan".into());
    }
    Ok(text.trim().to_owned())
}

/// The text of a Word document (.docx), without its layout.
///
/// # Errors
///
/// If it is damaged or protected.
pub(crate) fn docx(content: &[u8]) -> Result<String, BoxError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(content))?;
    let mut xml = String::new();
    archive
        .by_name("word/document.xml")
        .map_err(|_| "this is not a Word document")?
        // A small file can hide a huge one.
        .take(MAX_XML)
        .read_to_string(&mut xml)?;

    let mut reader = Reader::from_str(&xml);
    let mut text = String::new();
    let mut is_text = false;
    loop {
        match reader.read_event()? {
            Event::Start(tag) if tag.name().as_ref() == "w:t" => is_text = true,
            Event::End(tag) => match tag.name().as_ref() {
                "w:t" => is_text = false,
                "w:p" | "w:tr" => text.push('\n'),
                "w:tc" => {
                    // Cells of a line stay on it.
                    text.truncate(text.trim_end_matches('\n').len());
                    text.push('\t');
                }
                _ => {}
            },
            Event::Empty(tag) => match tag.name().as_ref() {
                "w:br" | "w:cr" => text.push('\n'),
                "w:tab" => text.push('\t'),
                _ => {}
            },
            Event::Text(part) if is_text => text.push_str(&part),
            Event::GeneralRef(entity) if is_text => match entity.resolve_char_ref()? {
                Some(character) => text.push(character),
                None => text.push_str(match entity.as_ref() {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    _ => "",
                }),
            },
            Event::Eof => break,
            _ => {}
        }
    }
    match text.trim() {
        "" => Err("this document holds no text".into()),
        text => Ok(text.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::write::SimpleFileOptions;

    use super::*;

    fn word(body: &str) -> Vec<u8> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        archive.start_file("word/document.xml", options).unwrap();
        write!(archive, "<w:document><w:body>{body}</w:body></w:document>").unwrap();
        archive.finish().unwrap().into_inner()
    }

    #[test]
    fn word_documents_are_read_line_by_line() {
        let paragraph = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
        let row = format!(
            "<w:tbl><w:tr><w:tc>{}</w:tc><w:tc>{}</w:tc></w:tr></w:tbl>",
            paragraph("Tea"),
            paragraph("800")
        );
        let content = word(&format!(
            "{}{row}{}",
            paragraph("R&amp;D &#233;t&eacute;"),
            paragraph("End")
        ));
        assert_eq!(docx(&content).unwrap(), "R&D ét\nTea\t800\t\nEnd");
        assert!(docx(&word("")).is_err());
        assert!(docx(b"not a document").is_err());
    }

    #[test]
    fn damaged_pdf_files_are_refused() {
        assert!(pdf(b"%PDF-").is_err());
        assert!(pdf(b"").is_err());
    }
}
