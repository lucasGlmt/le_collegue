//! What documents made by other programs say.

use std::io::{Cursor, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use calamine::{DataRef, ExcelDateTime, Reader as _, SheetType, Xlsx};
use engine::BoxError;
use quick_xml::Reader;
use quick_xml::events::Event;
use serde_json::Value;

/// Longest content of a Word or Excel document, in bytes, once decompressed.
const MAX_XML: u64 = 50 * 1024 * 1024;

/// Longest text of an Excel document, in bytes: the same as for a text file.
const MAX_TEXT: usize = 1024 * 1024;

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

/// Longest table given to a script, in cells, the empty ones included.
const MAX_CELLS: usize = 2_000_000;

type Workbook<'a> = Xlsx<Cursor<&'a [u8]>>;

/// Opens an Excel document, unless it is too big.
fn open(content: &[u8]) -> Result<Workbook<'_>, BoxError> {
    // A small file can hide a huge one.
    let mut archive = zip::ZipArchive::new(Cursor::new(content))
        .map_err(|error| format!("this is not an Excel document: {error}"))?;
    let mut size = 0;
    for index in 0..archive.len() {
        let file = archive.by_index_raw(index)?;
        // The others, such as pictures, are not read.
        if file.name()?.ends_with(".xml") {
            size += file.size();
        }
    }
    if size > MAX_XML {
        return Err("this document is too big to be read".into());
    }

    let workbook = Xlsx::new(Cursor::new(content));
    Ok(workbook.map_err(|error| format!("this is not an Excel document: {error}"))?)
}

/// The sheets that hold cells.
fn names(workbook: &Workbook<'_>) -> Vec<String> {
    let sheets = workbook.sheets_metadata().iter();
    sheets
        .filter(|sheet| sheet.typ == SheetType::WorkSheet)
        .map(|sheet| sheet.name.clone())
        .collect()
}

/// The names of the sheets of an Excel document.
///
/// # Errors
///
/// If it is damaged, protected or too big.
pub(crate) fn sheets(content: &[u8]) -> Result<Vec<String>, BoxError> {
    Ok(names(&open(content)?))
}

/// The rows of a sheet of an Excel document. Numbers stay numbers, and empty cells are null.
///
/// # Errors
///
/// If it is damaged, protected or too big.
pub(crate) fn table(content: &[u8], sheet: &str) -> Result<Vec<Vec<Value>>, BoxError> {
    let mut workbook = open(content)?;
    let mut cells = workbook.worksheet_cells_reader(sheet)?;
    let mut rows: Vec<Vec<Value>> = Vec::new();
    let mut size = 0;
    while let Some(cell) = cells.next_cell_with_formula()? {
        let value = match (&cell.value, cell.formula) {
            (DataRef::Int(number), _) => Value::from(*number),
            (DataRef::Float(number), _) => Value::from(*number),
            (DataRef::Bool(value), _) => Value::from(*value),
            (value, formula) => match (shown(value), formula) {
                // Some programs do not keep the result.
                (text, Some(formula)) if text.is_empty() => format!("={formula}").into(),
                (text, _) if text.is_empty() => continue,
                (text, _) => text.into(),
            },
        };
        let (row, column) = (cell.pos.0 as usize, cell.pos.1 as usize);
        let width = rows.get(row).map_or(0, Vec::len);
        size += (row + 1).saturating_sub(rows.len()) + (column + 1).saturating_sub(width);
        if size > MAX_CELLS {
            return Err("this sheet is too big to be read".into());
        }
        rows.resize(rows.len().max(row + 1), Vec::new());
        let row = &mut rows[row];
        row.resize(row.len().max(column + 1), Value::Null);
        row[column] = value;
    }
    Ok(rows)
}

/// The text of an Excel document (.xlsx), without its layout: the sheets that are not empty,
/// with a line for each row, and tabs between the cells.
///
/// # Errors
///
/// If it is damaged, protected or too big: a part of a table would lead to wrong totals.
pub(crate) fn xlsx(content: &[u8]) -> Result<String, BoxError> {
    let mut workbook = open(content)?;
    let mut text = String::new();
    for name in names(&workbook) {
        // Cell by cell: a whole sheet would keep in memory all the empty cells between two others.
        let mut cells = workbook.worksheet_cells_reader(&name)?;
        // Where the last one written is.
        let mut last = None;
        while let Some(cell) = cells.next_cell_with_formula()? {
            let value = match (shown(&cell.value), cell.formula) {
                // Some programs do not keep the result.
                (value, Some(formula)) if value.is_empty() => format!("={formula}"),
                (value, _) => value,
            };
            if value.is_empty() {
                continue;
            }
            let (row, column) = cell.pos;
            let skipped = match last {
                None => {
                    text.push_str(&format!("\n----\nSHEET {name}\n"));
                    column
                }
                Some((last_row, _)) if last_row != row => {
                    text.push('\n');
                    column
                }
                Some((_, last_column)) => column.saturating_sub(last_column),
            };
            text.extend((0..skipped).map(|_| '\t'));
            text.push_str(&value);
            if text.len() > MAX_TEXT {
                return Err("this document is too big to be read".into());
            }
            last = Some((row, column));
        }
    }
    match text.trim() {
        "" => Err("this document holds no text".into()),
        text => Ok(text.to_owned()),
    }
}

/// What a cell says, on one line.
fn shown(cell: &DataRef) -> String {
    match cell {
        DataRef::Empty => String::new(),
        DataRef::Int(number) => number.to_string(),
        DataRef::Float(number) => number.to_string(),
        DataRef::Bool(value) => value.to_string(),
        DataRef::Error(error) => error.to_string(),
        DataRef::DateTime(date) => shown_date(date),
        DataRef::DateTimeIso(text) | DataRef::DurationIso(text) => text.clone(),
        DataRef::String(text) => on_one_line(text),
        DataRef::SharedString(text) => on_one_line(text),
    }
}

/// Lines and tabs would look like other cells.
fn on_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Excel keeps dates as a number of days.
fn shown_date(date: &ExcelDateTime) -> String {
    let days = date.as_f64();
    if date.is_duration() {
        let seconds = (days.abs() * 86_400.0).round() as u64;
        let sign = if days < 0.0 { "-" } else { "" };
        let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
        return format!("{sign}{hours}:{minutes:02}:{:02}", seconds % 60);
    }
    let (year, month, day, hours, minutes, seconds, _) = date.to_ymd_hms_milli();
    let time = format!("{hours:02}:{minutes:02}:{seconds:02}");
    let day = format!("{year}-{month:02}-{day:02}");
    match (days < 1.0, days.fract() == 0.0) {
        (true, _) => time,
        (_, true) => day,
        _ => format!("{day} {time}"),
    }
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

    /// A workbook whose sheets have these rows, with a date (1), a date with its time (2), a
    /// time (3) and a duration (4) as styles.
    fn excel(sheets: &[(&str, &str)]) -> Vec<u8> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let mut add = |name: &str, content: &str| {
            let options = SimpleFileOptions::default();
            archive.start_file(name, options).unwrap();
            archive.write_all(content.as_bytes()).unwrap();
        };
        add(
            "_rels/.rels",
            r#"<Relationships><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        );
        let (mut names, mut links) = (String::new(), String::new());
        for (index, (name, rows)) in sheets.iter().enumerate() {
            names += &format!(r#"<sheet name="{name}" sheetId="{index}" r:id="r{index}"/>"#);
            links += &format!(
                r#"<Relationship Id="r{index}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/{index}.xml"/>"#
            );
            let sheet = format!("<worksheet><sheetData>{rows}</sheetData></worksheet>");
            add(&format!("xl/worksheets/{index}.xml"), &sheet);
        }
        add(
            "xl/workbook.xml",
            &format!("<workbook><sheets>{names}</sheets></workbook>"),
        );
        add(
            "xl/_rels/workbook.xml.rels",
            &format!("<Relationships>{links}</Relationships>"),
        );
        add(
            "xl/styles.xml",
            r#"<styleSheet><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="22"/><xf numFmtId="21"/><xf numFmtId="46"/></cellXfs></styleSheet>"#,
        );
        add(
            "xl/sharedStrings.xml",
            "<sst><si><t>Tea &amp; co</t></si><si><t>Two\nlines</t></si></sst>",
        );
        archive.finish().unwrap().into_inner()
    }

    #[test]
    fn excel_documents_are_read_sheet_by_sheet() {
        let sales = r#"
            <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>
            <row r="3"><c r="A3"><v>800</v></c><c r="B3"/><c r="D3"><v>12.5</v></c></row>
            <row r="4"><c r="B4"><f>A3*2</f><v>1600</v></c><c r="C4"><f>A3*3</f></c></row>"#;
        let dates = r#"<row r="1"><c r="A1" s="1"><v>45943</v></c><c r="B1" s="2"><v>45943.5</v></c><c r="C1" s="3"><v>0.25</v></c><c r="D1" s="4"><v>1.5</v></c></row>"#;
        let content = excel(&[("Sales", sales), ("Empty", ""), ("Dates", dates)]);
        assert_eq!(
            xlsx(&content).unwrap(),
            "----\nSHEET Sales\nTea & co\tTwo lines\n800\t\t\t12.5\n\t1600\t=A3*3\n\
             ----\nSHEET Dates\n2025-10-13\t2025-10-13 12:00:00\t06:00:00\t36:00:00"
        );
    }

    #[test]
    fn sheets_are_given_to_scripts_with_their_numbers() {
        let rows = r#"<row r="2"><c r="A2"><v>800</v></c><c r="C2" t="s"><v>0</v></c><c r="D2" s="1"><v>45943</v></c><c r="E2"><f>A2*3</f></c></row>"#;
        let content = excel(&[("Sales", rows), ("Empty", "")]);
        assert_eq!(sheets(&content).unwrap(), ["Sales", "Empty"]);
        assert_eq!(
            serde_json::to_string(&table(&content, "Sales").unwrap()).unwrap(),
            r#"[[],[800.0,null,"Tea & co","2025-10-13","=A2*3"]]"#
        );
        assert!(table(&content, "Empty").unwrap().is_empty());
        let far = r#"<row r="1048576"><c r="A1048576"><v>1</v></c></row>"#;
        assert!(table(&excel(&[("Far", far)]), "Far").is_ok());
        let wide: String = (1..200)
            .map(|row| format!(r#"<row r="{row}"><c r="XFD{row}"><v>2</v></c></row>"#))
            .collect();
        assert!(table(&excel(&[("Wide", &wide)]), "Wide").is_err());
    }

    #[test]
    fn excel_documents_are_never_read_in_part() {
        let row = |text: &str| format!(r#"<row r="1"><c r="A1" t="str"><v>{text}</v></c></row>"#);
        assert!(xlsx(&excel(&[("Big", &row(&"a".repeat(MAX_TEXT / 2)))])).is_ok());
        let error = xlsx(&excel(&[("Big", &row(&"a".repeat(MAX_TEXT)))])).unwrap_err();
        assert!(error.to_string().contains("too big"), "{error}");
        // Hardly bigger once compressed.
        let huge = " ".repeat(MAX_XML as usize);
        let error = xlsx(&excel(&[("Huge", &huge)])).unwrap_err();
        assert!(error.to_string().contains("too big"), "{error}");
        // Two cells far from each other do not fill the memory.
        let far = r#"<row r="1"><c r="A1"><v>1</v></c></row><row r="1048576"><c r="XFD1048576"><v>2</v></c></row>"#;
        assert!(xlsx(&excel(&[("Far", far)])).unwrap().ends_with("\t2"));

        assert!(xlsx(&excel(&[("Empty", "")])).is_err());
        assert!(xlsx(&word("")).is_err());
        assert!(xlsx(b"not a document").is_err());
    }

    #[test]
    fn damaged_pdf_files_are_refused() {
        assert!(pdf(b"%PDF-").is_err());
        assert!(pdf(b"").is_err());
    }
}
