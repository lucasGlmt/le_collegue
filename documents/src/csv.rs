/// The rows of a table written as text, whatever separates its cells: a comma, a semicolon as in
/// the files of Excel in many countries, or a tab.
pub fn csv(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let separator = separator(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut is_quoted = false;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            // Two quotes are one of the text.
            '"' if is_quoted && characters.peek() == Some(&'"') => {
                characters.next();
                cell.push('"');
            }
            '"' if is_quoted => is_quoted = false,
            _ if is_quoted => cell.push(character),
            '"' if cell.is_empty() => is_quoted = true,
            '\r' if characters.peek() == Some(&'\n') => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            _ if character == separator => row.push(std::mem::take(&mut cell)),
            _ => cell.push(character),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// The one of the first line. Commas come last, as they are also found in texts and numbers.
fn separator(text: &str) -> char {
    let mut is_quoted = false;
    let mut found = ',';
    for character in text.chars() {
        match character {
            '"' => is_quoted = !is_quoted,
            _ if is_quoted => {}
            '\n' => break,
            '\t' => return '\t',
            ';' => found = ';',
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_read_whatever_separates_their_cells() {
        let expected = [["Thé, vert", "1,5"], ["a \"b\"\nc", ""]];
        for (text, separator) in [
            ("\"Thé, vert\";1,5\r\n\"a \"\"b\"\"\nc\";\r\n", "semicolon"),
            (
                "\u{feff}\"Thé, vert\",\"1,5\"\n\"a \"\"b\"\"\nc\",",
                "comma",
            ),
            ("Thé, vert\t1,5\n\"a \"\"b\"\"\nc\"\t", "tab"),
        ] {
            assert_eq!(csv(text), expected, "{separator}");
        }
    }

    #[test]
    fn anything_is_a_table() {
        assert!(csv("").is_empty());
        assert_eq!(csv("a"), [["a"]]);
        assert_eq!(csv("a\n\nb"), [["a"], [""], ["b"]]);
        // Never closed, or in the middle of a cell.
        assert_eq!(csv("\"a\nb"), [["a\nb"]]);
        assert_eq!(csv("5\" x"), [["5\" x"]]);
    }
}
