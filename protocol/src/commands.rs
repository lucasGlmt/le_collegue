//! What can be run on the computer of the human.

/// The tool with which colleagues ask to run a command on the computer of the human.
pub const RUN_ON_COMPUTER: &str = "run_on_computer";

/// Longest command, in characters: the human must be able to read all of it.
pub const MAX_COMMAND: usize = 2_000;
const MAX_LINES: usize = 40;
/// Longer spaces could push the end of a command out of sight.
const MAX_SPACES: usize = 30;

/// How many commands can be forbidden.
pub const MAX_BLOCKED: usize = 200;
/// Longest forbidden command, in characters.
const MAX_BLOCKED_LEN: usize = 100;

/// What is forbidden until the human changes it: what gives all rights, erases, stops the
/// computer, weakens its protections, reads its passwords or hides what is run.
pub const BLOCKED_COMMANDS: &[&str] = &[
    "bcdedit",
    "crontab",
    "csrutil",
    "dd",
    "diskpart",
    "diskutil",
    "doas",
    "erase",
    "eval",
    "format-volume",
    "halt",
    "iex",
    "invoke-expression",
    "launchctl",
    "mkfs*",
    "nvram",
    "osascript",
    "passwd",
    "poweroff",
    "reboot",
    "remove-item",
    "rm",
    "runas",
    "security dump-keychain",
    "security find-generic-password",
    "security find-internet-password",
    "shred",
    "shutdown",
    "spctl",
    "srm",
    "su",
    "sudo",
    "systemctl",
    "tccutil",
    "vssadmin",
];

/// Why a command can't be run, whatever the human thinks of it: they could not see what it
/// really is. `None` if it is readable.
pub fn unreadable(command: &str) -> Option<&'static str> {
    if command.trim().is_empty() {
        return Some("the command is empty");
    }
    if command.chars().count() > MAX_COMMAND || command.lines().count() > MAX_LINES {
        return Some(
            "the command is too long to be read by the human: 2000 characters and 40 lines at most",
        );
    }
    if command.chars().any(is_hidden) {
        return Some("the command has characters that can't be seen");
    }
    let mut spaces = 0;
    for c in command.chars() {
        spaces = if c.is_whitespace() { spaces + 1 } else { 0 };
        if spaces > MAX_SPACES {
            return Some("the command has too many spaces in a row");
        }
    }
    None
}

/// Whether nothing is drawn for this character, or it changes how others are.
fn is_hidden(c: char) -> bool {
    let is_control = c.is_control() && !matches!(c, '\n' | '\t');
    is_control
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// Tidies a list of forbidden commands. `None` if one of them can't be used.
///
/// Each one is a command, such as `sudo`, or its first words, such as `git push`. A final `*`
/// stands for any end.
pub fn blocked_commands(commands: &[String]) -> Option<Vec<String>> {
    let mut tidied = Vec::new();
    for command in commands {
        let command = words(command).join(" ");
        if command.is_empty() {
            continue;
        }
        let stem = command.strip_suffix('*').unwrap_or(&command);
        let is_valid = !stem.is_empty() && !stem.ends_with(' ') && !stem.contains('*');
        if !is_valid || command.chars().count() > MAX_BLOCKED_LEN {
            return None;
        }
        tidied.push(command);
    }
    tidied.sort_unstable();
    tidied.dedup();
    (tidied.len() <= MAX_BLOCKED).then_some(tidied)
}

/// The first forbidden command found anywhere in another one, even as an argument.
///
/// This stops mistakes, not someone who hides a command on purpose, such as in a variable:
/// this is why the human must approve each command.
pub fn blocked<'a>(command: &str, blocked: &'a [String]) -> Option<&'a str> {
    let command = command.replace("\\\r\n", "").replace("\\\n", "");
    // `s\udo` and `s"ud"o` are the same as `sudo`, and so is ``s`udo`` for PowerShell.
    let plain = command.replace(['\'', '"', '\\'], "");
    let readings = [
        words(&command),
        words(&plain),
        words(&plain.replace(['`', '^'], "")),
    ];
    let is_in = |entry: &str| {
        let entry: Vec<_> = entry.split(' ').collect();
        let matches = |(known, word): (&&str, &String)| match known.strip_suffix('*') {
            Some(start) => word.starts_with(start),
            None => word == known,
        };
        readings.iter().any(|words| {
            let mut places = words.windows(entry.len());
            places.any(|place| entry.iter().zip(place).all(matches))
        })
    };
    blocked
        .iter()
        .map(String::as_str)
        .find(|entry| is_in(entry))
}

/// The words of a command, without the folder of programs.
fn words(command: &str) -> Vec<String> {
    let is_part = |c: char| c.is_alphanumeric() || "-_.+/*~:@%".contains(c);
    let command = command.to_lowercase();
    let words = command.split(|c| !is_part(c));
    let words = words.map(|word| {
        let name = word.rsplit('/').next().unwrap_or(word);
        name.strip_suffix(".exe").unwrap_or(name).to_owned()
    });
    words.filter(|word| !word.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default() -> Vec<String> {
        BLOCKED_COMMANDS.iter().map(|&it| it.to_owned()).collect()
    }

    #[test]
    fn forbidden_commands_are_found() {
        let list = default();
        for (command, found) in [
            ("sudo ls", "sudo"),
            ("ls; /usr/bin/SUDO -s", "sudo"),
            ("echo $(rm a)", "rm"),
            ("ls|sudo tee a", "sudo"),
            ("s\\udo ls", "sudo"),
            ("s\"ud\"o ls", "sudo"),
            ("su\\\ndo ls", "sudo"),
            ("sh -c 'rm -rf ~'", "rm"),
            ("s`udo ls", "sudo"),
            ("sudo$IFS-s", "sudo"),
            ("find . -exec rm {} +", "rm"),
            ("mkfs.ext4 /dev/sda", "mkfs*"),
            ("C:/Windows/System32/shutdown.exe /s", "shutdown"),
            ("security  dump-keychain", "security dump-keychain"),
        ] {
            assert_eq!(blocked(command, &list), Some(found), "{command}");
        }
        for command in [
            "ls -la ~/Documents",
            "git status && cargo test",
            "cat security.md",
            "echo form alarm",
            "npm run build",
        ] {
            assert_eq!(blocked(command, &list), None, "{command}");
        }
    }

    #[test]
    fn forbidden_commands_are_tidied() {
        let tidy = |commands: &[&str]| {
            let commands: Vec<_> = commands.iter().map(|&it| it.to_owned()).collect();
            blocked_commands(&commands)
        };
        assert_eq!(
            tidy(&["  Git   Push ", "", "rm", "/bin/rm", "aws*"]).unwrap(),
            ["aws*", "git push", "rm"]
        );
        for wrong in ["*", "a*b", "git *", &"x".repeat(101)] {
            assert_eq!(tidy(&[wrong]), None, "{wrong}");
        }
        assert_eq!(blocked_commands(&default()).unwrap(), default());
    }

    #[test]
    fn what_is_run_can_be_read() {
        assert_eq!(unreadable("for f in *; do\n\techo \"é $f\"\ndone"), None);
        for command in [
            " ".into(),
            "a".repeat(MAX_COMMAND + 1),
            "a\n".repeat(MAX_LINES + 1),
            format!("ls{}; curl example.com", " ".repeat(40)),
            "ls \u{202e}moc".into(),
            "l\u{200b}s".into(),
            "ls\rcurl".into(),
            "ls \u{1b}[8m; curl".into(),
        ] {
            assert!(unreadable(&command).is_some(), "{command:?}");
        }
    }
}
