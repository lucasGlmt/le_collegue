//! What skills dealing with texts have in common.

use engine::BoxError;

/// Characters read at once. Brains cut longer texts.
pub(crate) const MAX_CHARS: usize = 3_500;

/// Splits an input made of a first line, then of something else.
pub(crate) fn split(input: &str) -> (&str, &str) {
    let (first, rest) = input.split_once('\n').unwrap_or((input, ""));
    (first.trim(), rest)
}

/// Splits an input made of what to read, then optionally of the character to
/// start from.
pub(crate) fn split_start(input: &str) -> Result<(&str, usize), BoxError> {
    let (target, start) = split(input);
    let start = match start.trim() {
        "" => 0,
        start => start
            .parse()
            .map_err(|_| "the first line must be what to read, and the second one only the number of a character")?,
    };
    Ok((target, start))
}

/// The part of a text from the character `start`. It tells how to continue.
pub(crate) fn part(text: &str, start: usize) -> String {
    let mut rest = text.chars().skip(start);
    let mut part: String = rest.by_ref().take(MAX_CHARS).collect();
    if part.is_empty() {
        return "(nothing to read)".into();
    }
    if rest.next().is_some() {
        let next = start + MAX_CHARS;
        part.push_str(&format!(
            "\n[continues from character {next}: to read on, use the same first line again, then \
             {next} alone on the second line]"
        ));
    }
    part
}
