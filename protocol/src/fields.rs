//! What each part of the input of a tool is, for humans to know what they approve.

/// A part of what a colleague asks to approve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Stable identifier, to be translated.
    pub name: &'static str,
    /// Written by the colleague: nothing in it must be interpreted.
    pub value: String,
    /// Whether this is what is written, sent or published, often on several lines.
    pub is_content: bool,
}

/// The parts of an input, read as the tool will read it.
///
/// `None` if there is nothing to name, if the tool is not known here, or if the input is not
/// as expected: it must then be shown as it is, for nothing to be hidden.
pub fn fields(skill: &str, input: &str) -> Option<Vec<Field>> {
    // Whatever it starts with.
    if skill == crate::RUN_ON_COMPUTER {
        return Some(vec![content("command", input)]);
    }
    // MCP servers may have tools with the same names, whose inputs are in JSON.
    if input.trim_start().starts_with('{') {
        return None;
    }
    match skill {
        "read_web_page" => page(input),
        "create_file" | "replace_file" => file(input),
        "send_mail" => mail(input),
        "add_event" => event(input),
        "create_issue" => issue(input),
        "comment_issue" => comment(input),
        "close_issue" => closing(input),
        "reopen_issue" => reopening(input),
        "label_issue" => labels(input),
        _ => None,
    }
}

fn short(name: &'static str, value: &str) -> Field {
    Field {
        name,
        value: value.to_owned(),
        is_content: false,
    }
}

fn content(name: &'static str, value: &str) -> Field {
    Field {
        is_content: true,
        ..short(name, value)
    }
}

fn page(input: &str) -> Option<Vec<Field>> {
    let (address, start) = input.split_once('\n')?;
    let (address, start) = (address.trim(), start.trim());
    // Without a second line, the title already tells what it is.
    start.parse::<usize>().ok()?;
    (!address.is_empty()).then(|| vec![short("address", address), short("start", start)])
}

fn file(input: &str) -> Option<Vec<Field>> {
    let (path, text) = input.split_once('\n').unwrap_or((input, ""));
    let path = path.trim();
    (!path.is_empty()).then(|| vec![short("file", path), content("content", text)])
}

fn mail(input: &str) -> Option<Vec<Field>> {
    let input = input.replace("\r\n", "\n");
    let (headers, text) = input.trim_start().split_once("\n\n")?;
    let mut fields: Vec<Field> = Vec::new();
    for line in headers.lines() {
        let (name, value) = line.split_once(':')?;
        let name = match name.trim().to_lowercase().as_str() {
            "to" => "to",
            "cc" => "cc",
            "subject" => "subject",
            "reply to mail" => "reply_to",
            _ => return None,
        };
        if fields.iter().any(|field| field.name == name) {
            return None;
        }
        fields.push(short(name, value.trim()));
    }
    fields.iter().find(|field| field.name == "to")?;
    fields.push(content("text", text.trim()));
    Some(fields)
}

fn event(input: &str) -> Option<Vec<Field>> {
    let mut lines = input.trim().splitn(4, '\n').map(str::trim);
    let (start, end, title) = (lines.next()?, lines.next()?, lines.next()?);
    if [start, end, title].contains(&"") {
        return None;
    }
    let mut fields = vec![
        short("event_start", start),
        short("event_end", end),
        short("title", title),
    ];
    let description = lines.next().filter(|text| !text.is_empty());
    fields.extend(description.map(|text| content("description", text)));
    Some(fields)
}

/// The first line that is not blank, and what follows.
fn head(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    (first.trim(), rest)
}

fn repository(input: &str) -> Option<(Field, &str)> {
    let (name, rest) = head(input);
    let is_one = name.split('/').count() == 2 && !name.contains(char::is_whitespace);
    is_one.then(|| (short("repository", name), rest))
}

fn issue(input: &str) -> Option<Vec<Field>> {
    let (repository, rest) = repository(input)?;
    let (title, text) = head(rest);
    if title.is_empty() {
        return None;
    }
    let mut fields = vec![repository, short("title", title)];
    let text = Some(text.trim()).filter(|text| !text.is_empty());
    fields.extend(text.map(|text| content("description", text)));
    Some(fields)
}

fn comment(input: &str) -> Option<Vec<Field>> {
    let (repository, rest) = repository(input)?;
    let (number, text) = head(rest);
    let number = number.trim_start_matches('#');
    number.parse::<u64>().ok()?;
    let text = Some(text.trim()).filter(|text| !text.is_empty())?;
    Some(vec![
        repository,
        short("number", number),
        content("comment", text),
    ])
}

/// An issue that exists, and what follows.
fn numbered(input: &str) -> Option<(Vec<Field>, &str)> {
    let (repository, rest) = repository(input)?;
    let (number, rest) = head(rest);
    let number = number.trim_start_matches('#');
    number.parse::<u64>().ok()?;
    Some((vec![repository, short("issue", number)], rest))
}

fn closing(input: &str) -> Option<Vec<Field>> {
    let (mut fields, rest) = numbered(input)?;
    let (reason, rest) = head(rest);
    let field = match reason {
        "completed" | "not planned" => short("reason", reason),
        _ => {
            let other = reason.strip_prefix("duplicate of ")?.trim();
            let other = other.trim_start_matches('#');
            other.parse::<u64>().ok()?;
            short("duplicate_of", other)
        }
    };
    fields.push(field);
    rest.trim().is_empty().then_some(fields)
}

fn reopening(input: &str) -> Option<Vec<Field>> {
    let (fields, rest) = numbered(input)?;
    rest.trim().is_empty().then_some(fields)
}

fn labels(input: &str) -> Option<Vec<Field>> {
    let (mut fields, rest) = numbered(input)?;
    let (mut added, mut removed) = (String::new(), String::new());
    for line in rest.lines().filter(|line| !line.trim().is_empty()) {
        let (name, names) = line.split_once(':')?;
        let list = match name.trim() {
            "add" => &mut added,
            "remove" => &mut removed,
            _ => return None,
        };
        // Only one line would be read.
        if !list.is_empty() {
            return None;
        }
        let names = names.split(',').map(str::trim);
        let names: Vec<_> = names.filter(|name| !name.is_empty()).collect();
        *list = names.join(", ");
    }
    for (name, list) in [("labels_added", added), ("labels_removed", removed)] {
        if !list.is_empty() {
            fields.push(short(name, &list));
        }
    }
    (fields.len() > 2).then_some(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(skill: &str, input: &str) -> Vec<(&'static str, String)> {
        let fields = fields(skill, input).unwrap_or_default().into_iter();
        fields.map(|field| (field.name, field.value)).collect()
    }

    fn pairs(all: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
        all.iter().map(|(n, v)| (*n, (*v).to_owned())).collect()
    }

    #[test]
    fn inputs_are_named() {
        for (skill, input, expected) in [
            (
                "comment_issue",
                "a/b\n#34\nIt works.\nTitle: no",
                &[
                    ("repository", "a/b"),
                    ("number", "34"),
                    ("comment", "It works.\nTitle: no"),
                ][..],
            ),
            (
                "create_issue",
                "a/b\n\nA bug\n",
                &[("repository", "a/b"), ("title", "A bug")],
            ),
            (
                "close_issue",
                "a/b\n#34\nduplicate of #12\n",
                &[
                    ("repository", "a/b"),
                    ("issue", "34"),
                    ("duplicate_of", "12"),
                ],
            ),
            (
                "close_issue",
                "a/b\n34\nnot planned",
                &[
                    ("repository", "a/b"),
                    ("issue", "34"),
                    ("reason", "not planned"),
                ],
            ),
            (
                "reopen_issue",
                "a/b\n34",
                &[("repository", "a/b"), ("issue", "34")],
            ),
            (
                "label_issue",
                "a/b\n34\nremove: to sort\nadd: bug,ui",
                &[
                    ("repository", "a/b"),
                    ("issue", "34"),
                    ("labels_added", "bug, ui"),
                    ("labels_removed", "to sort"),
                ],
            ),
            (
                "add_event",
                "2026-12-24\n2026-12-25\nSki\nBring\ngloves",
                &[
                    ("event_start", "2026-12-24"),
                    ("event_end", "2026-12-25"),
                    ("title", "Ski"),
                    ("description", "Bring\ngloves"),
                ],
            ),
            (
                "send_mail",
                "To: a@b.c\r\ncc: d@e.f\r\nSubject: Re: Hi\r\nReply to mail: 17-5\r\n\r\nYes\r\n\r\nCc: x",
                &[
                    ("to", "a@b.c"),
                    ("cc", "d@e.f"),
                    ("subject", "Re: Hi"),
                    ("reply_to", "17-5"),
                    ("text", "Yes\n\nCc: x"),
                ],
            ),
            (
                "replace_file",
                "a.txt\n\n one\n",
                &[("file", "a.txt"), ("content", "\n one\n")],
            ),
            (
                "create_file",
                "a.txt",
                &[("file", "a.txt"), ("content", "")],
            ),
            (
                "read_web_page",
                "https://a.fr\n3500",
                &[("address", "https://a.fr"), ("start", "3500")],
            ),
        ] {
            assert_eq!(read(skill, input), pairs(expected), "{skill}");
        }
    }

    #[test]
    fn what_is_not_as_expected_is_left_as_it_is() {
        for (skill, input) in [
            ("read_web_page", "https://a.fr"),
            ("read_web_page", "https://a.fr\nnext"),
            ("comment_issue", "a/b\nthe last one\nHi"),
            ("comment_issue", "a/b\n34"),
            ("comment_issue", "{\"repository\": \"a\"}"),
            ("create_issue", "a/b"),
            ("close_issue", "a/b\n34"),
            ("close_issue", "a/b\n34\nbecause"),
            ("close_issue", "a/b\n34\ncompleted\nor not"),
            ("reopen_issue", "a/b\n34\nplease"),
            ("label_issue", "a/b\n34\nset: bug"),
            ("label_issue", "a/b\n34\nadd: bug\nadd: ui"),
            ("label_issue", "a/b\n34"),
            ("add_event", "2026-12-24\n2026-12-25"),
            ("add_event", "2026-12-24\n\nSki"),
            ("send_mail", "To: a@b.c\nSubject: Hi"),
            ("send_mail", "To: a@b.c\nBcc: d@e.f\n\nHi"),
            ("send_mail", "To: a@b.c\nTo: d@e.f\n\nHi"),
            ("send_mail", "Subject: Hi\n\nHi"),
            ("replace_file", "\na.txt\none"),
            ("create_file", "{\n\"path\": \"a.txt\"\n}"),
            ("a_new_skill", "a/b\n34\nHi"),
        ] {
            assert_eq!(fields(skill, input), None, "{skill}: {input}");
        }
    }
}
