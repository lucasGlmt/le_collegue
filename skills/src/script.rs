//! Lets agents compute with programs instead of doing it by head.
//!
//! Programs are written in JavaScript, and can only read the files of the workspace and
//! write their result: there is no network, no command, no clock to wait for and nothing to
//! change. Each one runs in its own process, that knows no secret and is killed if it is too
//! long. This process is the server itself, started with other arguments: see [`main`].

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use engine::{BoxError, Skill};
use rquickjs::{CatchResultExt, Context, Ctx, Exception, Function, Object, Runtime, Value};
use serde::{Deserialize, Serialize};

use crate::extract;
use crate::files::{MAX_BINARY_SIZE, Workspace};
use crate::text::MAX_CHARS;

/// The argument of the server that runs a script instead.
pub const ARGUMENT: &str = "script";

/// How long a script can run.
const TIMEOUT: Duration = Duration::from_secs(20);
/// Memory that a script can use, in bytes.
const MAX_MEMORY: usize = 256 * 1024 * 1024;
/// What a script can read in total, in bytes.
const MAX_READ: u64 = 60 * 1024 * 1024;
/// Longest script, in bytes.
const MAX_SCRIPT: usize = 100_000;

/// Adds to JavaScript what scripts can use.
const PRELUDE: &str = include_str!("script.js");

/// How to run scripts.
#[derive(Debug, Clone)]
pub struct Scripts {
    program: PathBuf,
    workspace: PathBuf,
    timeout: Duration,
}

impl Scripts {
    /// Runs them with `program`, which must call [`main`] if its first argument is
    /// [`ARGUMENT`]. They read the files of the directory `workspace`.
    pub fn new(program: impl Into<PathBuf>, workspace: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            workspace: workspace.into(),
            timeout: TIMEOUT,
        }
    }

    /// Changes how long a script can run: 20 seconds by default.
    #[must_use]
    pub fn with_timeout(self, timeout: Duration) -> Self {
        Self { timeout, ..self }
    }

    /// The skill to run a script.
    pub fn skill(&self) -> Box<dyn Skill> {
        Box::new(RunScript(self.clone()))
    }

    fn run(&self, script: &str) -> Result<String, BoxError> {
        if script.len() > MAX_SCRIPT {
            return Err("this script is too long".into());
        }
        let mut command = Command::new(&self.program);
        command
            .arg(ARGUMENT)
            .arg(&self.workspace)
            // It holds the keys of the server.
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(time_zone) = std::env::var_os("TZ") {
            command.env("TZ", time_zone);
        }
        let mut process = Killed(command.spawn()?);
        let (input, output) = (process.0.stdin.take(), process.0.stdout.take());
        let (Some(mut input), Some(mut output)) = (input, output) else {
            return Err("scripts can't be run".into());
        };
        // Reads everything before running anything. Fails if it has already stopped, which is
        // told below.
        let _ = input.write_all(script.as_bytes());
        drop(input);
        // What is written is short, but must be read for the process to end.
        let reader = thread::spawn(move || {
            let mut answer = Vec::new();
            output.read_to_end(&mut answer).map(|_| answer)
        });

        let start = Instant::now();
        let status = loop {
            if let Some(status) = process.0.try_wait()? {
                break status;
            }
            if start.elapsed() > self.timeout {
                let seconds = self.timeout.as_secs();
                return Err(format!("the script was stopped after {seconds} seconds").into());
            }
            thread::sleep(Duration::from_millis(10));
        };
        let answer = reader.join().map_err(|_| "scripts can't be run")??;
        if !status.success() {
            return Err("the script stopped all of a sudden: it may use too much memory".into());
        }
        match serde_json::from_slice(&answer)? {
            Answer::Done(output) => Ok(output),
            Answer::Failed(error) => Err(error.into()),
        }
    }
}

/// A process that never outlives the wait for its result.
struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        // Fails if it has already ended.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What the process of a script writes.
#[derive(Serialize, Deserialize)]
enum Answer {
    Done(String),
    Failed(String),
}

/// Runs the script given on the standard input, with the files of this directory, then writes
/// what it answers.
///
/// # Errors
///
/// If the directory can't be opened. The failure of the script itself is an answer.
pub fn main(workspace: impl AsRef<Path>) -> Result<(), BoxError> {
    let mut script = String::new();
    std::io::stdin().read_to_string(&mut script)?;
    let answer = match evaluate(Workspace::open(workspace)?, &script) {
        Ok(output) => Answer::Done(output),
        Err(error) => Answer::Failed(error.to_string()),
    };
    serde_json::to_writer(std::io::stdout(), &answer)?;
    Ok(())
}

/// Files that a script reads.
struct Reader {
    workspace: Workspace,
    /// How much can still be read.
    left: Cell<u64>,
}

impl Reader {
    fn bytes(&self, path: &str) -> Result<Vec<u8>, BoxError> {
        let content = self.workspace.bytes(path, MAX_BINARY_SIZE)?;
        let left = self.left.get().checked_sub(content.len() as u64);
        self.left.set(left.ok_or("this script reads too much")?);
        Ok(content)
    }

    fn text(&self, path: &str) -> Result<String, BoxError> {
        if let Some(text) = self.workspace.document_text(path)? {
            return Ok(text);
        }
        let content = self.bytes(path)?;
        if content.contains(&0) {
            return Err("this is not a text".into());
        }
        Ok(match std::str::from_utf8(&content) {
            Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
            // As Excel writes CSV files on Windows.
            Err(_) => encoding_rs::WINDOWS_1252.decode(&content).0.into_owned(),
        })
    }

    fn sheets(&self, path: &str) -> Result<String, BoxError> {
        Ok(serde_json::to_string(&extract::sheets(
            &self.bytes(path)?,
        )?)?)
    }

    /// The rows of a sheet, or of the only one if there is no name.
    fn sheet(&self, path: &str, name: &str) -> Result<String, BoxError> {
        let content = self.bytes(path)?;
        let names = extract::sheets(&content)?;
        let name = match (name, names.as_slice()) {
            ("", [only]) => only,
            _ => names.iter().find(|known| *known == name).ok_or_else(|| {
                format!("give one of these sheets, as in table(path, sheet): {names:?}")
            })?,
        };
        Ok(serde_json::to_string(&extract::table(&content, name)?)?)
    }

    fn files(&self, folder: &str) -> Result<String, BoxError> {
        let entries = self.workspace.entries(folder)?.into_iter();
        let names: Vec<_> = entries
            .map(|entry| match entry.size {
                Some(_) => entry.path,
                None => entry.path + "/",
            })
            .collect();
        Ok(serde_json::to_string(&names)?)
    }
}

/// What a script printed, cut if it is too long.
#[derive(Default)]
struct Output {
    text: String,
    is_cut: bool,
}

impl Output {
    fn print(&mut self, line: &str) {
        if self.is_cut {
            return;
        }
        let left = MAX_CHARS.saturating_sub(self.text.chars().count());
        self.is_cut = line.chars().count() > left;
        self.text.extend(line.chars().take(left));
        if !self.is_cut {
            self.text.push('\n');
        }
    }

    fn finish(&self) -> String {
        match (self.text.trim_end(), self.is_cut) {
            ("", _) => "(the script printed nothing)".into(),
            (text, false) => text.into(),
            (text, true) => format!("{text}\n[cut here: print less]"),
        }
    }
}

fn evaluate(workspace: Workspace, script: &str) -> Result<String, BoxError> {
    let runtime = Runtime::new()?;
    runtime.set_memory_limit(MAX_MEMORY);
    let context = Context::full(&runtime)?;
    let reader = Rc::new(Reader {
        workspace,
        left: Cell::new(MAX_READ),
    });
    let output = Rc::new(RefCell::new(Output::default()));
    context.with(|ctx| -> Result<(), BoxError> {
        let shown = run(&ctx, &reader, &output, script).catch(&ctx);
        shown.map_err(|error| {
            let error = error.to_string();
            // What was printed may tell why.
            match output.borrow().text.trim_end() {
                "" => error.trim_end().into(),
                printed => format!("{}\nPrinted before:\n{printed}", error.trim_end()).into(),
            }
        })
    })?;
    let output = output.borrow().finish();
    Ok(output)
}

fn run<'js>(
    ctx: &Ctx<'js>,
    reader: &Rc<Reader>,
    output: &Rc<RefCell<Output>>,
    script: &str,
) -> rquickjs::Result<()> {
    /// Failures become exceptions, that tell why.
    fn thrown<T>(ctx: &Ctx<'_>, path: &str, result: Result<T, BoxError>) -> rquickjs::Result<T> {
        result.map_err(|error| Exception::throw_message(ctx, &format!("{path}: {error}")))
    }

    let host = Object::new(ctx.clone())?;
    let files = Rc::clone(reader);
    let read = move |ctx: Ctx<'js>, path: String| thrown(&ctx, &path, files.text(&path));
    host.set("read", Function::new(ctx.clone(), read)?)?;
    let files = Rc::clone(reader);
    let sheets = move |ctx: Ctx<'js>, path: String| thrown(&ctx, &path, files.sheets(&path));
    host.set("sheets", Function::new(ctx.clone(), sheets)?)?;
    let files = Rc::clone(reader);
    let sheet = move |ctx: Ctx<'js>, path: String, name: String| {
        thrown(&ctx, &path, files.sheet(&path, &name))
    };
    host.set("sheet", Function::new(ctx.clone(), sheet)?)?;
    let files = Rc::clone(reader);
    let list = move |ctx: Ctx<'js>, path: String| thrown(&ctx, &path, files.files(&path));
    host.set("files", Function::new(ctx.clone(), list)?)?;
    let printed = Rc::clone(output);
    let print = move |line: String| printed.borrow_mut().print(&line);
    host.set("print", Function::new(ctx.clone(), print)?)?;

    let prelude: Function<'js> = ctx.eval(PRELUDE)?;
    let show: Function<'js> = prelude.call((host,))?;
    let last: Value<'js> = ctx.eval(script)?;
    // As a calculator does.
    if output.borrow().text.is_empty() && !last.is_undefined() {
        let last: String = show.call((last,))?;
        output.borrow_mut().print(&last);
    }
    Ok(())
}

struct RunScript(Scripts);

impl Skill for RunScript {
    fn name(&self) -> &str {
        "run_script"
    }

    fn description(&self) -> &str {
        "Runs a JavaScript program, given as the input, and returns what it prints. Use it for \
         every calculation on data (sums, averages, counts, sorts, comparisons, dates), instead \
         of doing it by head: you make mistakes, it doesn't. It reads the files by itself, \
         even those too long for read_file: never copy their data into it. Besides the \
         language itself, it only has: \
         print(...values); \
         table(path), the rows of a CSV as arrays of texts; \
         table(path, sheet), the rows of a sheet of an .xlsx, with numbers as numbers, dates as \
         texts (2026-12-24) and null for empty cells; \
         sheets(path), the names of the sheets; \
         number(text), which reads \"1 234,56 €\" and throws if this is not a number; \
         read(path), the text of a file; \
         files(folder), the paths in a folder. \
         No network, no import, no async, and it can't write files: print the result, then use \
         create_file. Print the first rows before relying on columns. Print also how many rows \
         were used and those left out, and round amounts at the end only."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn is_read_only(&self) -> bool {
        true
    }

    fn is_source(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        self.0.run(input)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use uuid::Uuid;

    use super::*;

    /// Runs a script next to these files, and to a secret one.
    fn run_with(files: &[(&str, &[u8])], script: &str) -> Result<String, String> {
        let root = std::env::temp_dir().join(format!("script-test-{}", Uuid::new_v4()));
        let workspace = Workspace::open(root.join("workspace")).unwrap();
        fs::write(root.join("secret.txt"), "secret").unwrap();
        fs::write(root.join("workspace/.env"), "secret").unwrap();
        for (name, content) in files {
            fs::write(root.join("workspace").join(name), content).unwrap();
        }
        let result = evaluate(workspace, script).map_err(|error| error.to_string());
        fs::remove_dir_all(root).unwrap();
        result
    }

    fn run(script: &str) -> Result<String, String> {
        run_with(&[], script)
    }

    #[test]
    fn the_result_is_what_is_printed_or_the_last_value() {
        assert_eq!(run("1 + 1").unwrap(), "2");
        assert_eq!(
            run("print('a', 1, [2], {b: null}); 5").unwrap(),
            "a 1 [2] {\"b\":null}"
        );
        assert_eq!(run("const a = 1;").unwrap(), "(the script printed nothing)");
        let long = run("for (let i = 0; i < 5000; i++) print('é')").unwrap();
        assert!(long.ends_with("[cut here: print less]") && long.chars().count() < 4_000);
    }

    #[test]
    fn a_csv_is_summed() {
        // As Excel writes it on a French computer: "Café" is not in UTF-8.
        let csv = b"Nom;Ventes\r\nCaf\xe9;1 234,50 \x80\r\n\"Th\xe9; vert\";10\r\n\r\n";
        let script = "
            const [header, ...rows] = table('v.csv');
            print(header, rows.map(row => row[0]));
            print(rows.reduce((sum, row) => sum + number(row[1]), 0));";
        let output = run_with(&[("v.csv", csv)], script).unwrap();
        assert_eq!(
            output,
            "[\"Nom\",\"Ventes\"] [\"Café\",\"Thé; vert\"]\n1244.5"
        );
        let quoted = b"\xef\xbb\xbfa,b\n\"1 \"\"x\"\"\n2\",3";
        let output = run_with(&[("v.csv", quoted)], "table('v.csv')").unwrap();
        assert_eq!(output, r#"[["a","b"],["1 \"x\"\n2","3"]]"#);
    }

    #[test]
    fn numbers_are_read_or_refused_but_never_guessed() {
        let numbers = "['1 234,56', '1,234.5', '1.234.567', '1,234,567', '-3', '0,125', 7]";
        assert_eq!(
            run(&format!("{numbers}.map(text => number(text))")).unwrap(),
            "[1234.56,1234.5,1234567,1234567,-3,0.125,7]"
        );
        assert_eq!(run("number('1,234', '.')").unwrap(), "1234");
        for text in ["''", "'n/a'", "'12 %'", "'1,234'", "null", "'1-2'"] {
            assert!(run(&format!("number({text})")).is_err(), "{text}");
        }
    }

    #[test]
    fn scripts_only_see_the_workspace() {
        for path in ["../secret.txt", ".env", "/etc/hosts", "missing"] {
            let error = run(&format!("read('{path}')")).unwrap_err();
            assert!(error.contains(path), "{error}");
        }
        assert_eq!(
            run_with(&[("a.txt", b"x")], "files()").unwrap(),
            "[\"a.txt\"]"
        );
        for name in [
            "fetch",
            "require",
            "process",
            "std",
            "os",
            "setTimeout",
            "host",
        ] {
            assert_eq!(run(&format!("typeof {name}")).unwrap(), "undefined");
        }
        assert!(run("import('std').then(print); 1").is_ok_and(|output| output == "1"));
    }

    #[test]
    fn failures_tell_why() {
        let error = run("print('before');\nmissing()").unwrap_err();
        assert!(error.contains("missing is not defined"), "{error}");
        assert!(error.contains("before"), "{error}");
        assert!(run("let = ;").is_err());
        assert!(run("const f = () => f(); f()").is_err());
        assert!(run("const a = []; for (;;) a.push('x'.repeat(1e6) + a.length)").is_err());
    }
}
