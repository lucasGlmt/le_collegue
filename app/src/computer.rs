//! Runs commands of colleagues on this computer, if the human lets them.
//!
//! Only a command that was just approved here, as it was shown, is ever run: the server can't
//! ask for anything else.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use client::Api;
use gpui::{App, AppContext, Context, Entity, Global, Task};
use protocol::{Action, CommandOutcome, Computer, Mission, RUN_ON_COMPUTER, State};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::storage;

/// Between two times when the server is told that this computer is there.
const PRESENCE: Duration = Duration::from_secs(60);
/// How long the server has to hand over an approved command.
const CLAIM: Duration = Duration::from_secs(25);
const CLAIM_PAUSE: Duration = Duration::from_millis(300);
/// How long a command can run.
const TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// How long to wait for the end of what a command prints: a program that it left behind may
/// never close it.
const LAST_WORDS: Duration = Duration::from_secs(1);
/// What is kept of what a command prints, in bytes.
const MAX_OUTPUT: usize = 60_000;

/// What commands get of the environment of the app, which may hold secrets.
const VARIABLES: &[&str] = &[
    "APPDATA",
    "COMSPEC",
    "HOME",
    "LANG",
    "LC_ALL",
    "LOCALAPPDATA",
    "LOGNAME",
    "PATH",
    "PATHEXT",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "SHELL",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "TMP",
    "TMPDIR",
    "USER",
    "USERNAME",
    "USERPROFILE",
    "WINDIR",
];

/// Whether colleagues can ask to run commands here.
pub struct Permission {
    /// Identifies this computer until the app is closed.
    id: Uuid,
    /// Where the choice is kept, if it is.
    file: Option<PathBuf>,
    is_enabled: bool,
}

struct Shared(Entity<Permission>);

impl Global for Shared {}

/// Reads what the human chose. Without this, nothing can be run.
pub fn init(file: Option<PathBuf>, cx: &mut App) {
    let permission = cx.new(|_| Permission::new(file));
    cx.set_global(Shared(permission));
}

/// `None` in the demo.
pub fn permission(cx: &App) -> Option<Entity<Permission>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

/// Whether this would run a command that is not allowed here.
pub fn is_refused(skill: &str, cx: &App) -> bool {
    skill == RUN_ON_COMPUTER && !permission(cx).is_some_and(|it| it.read(cx).is_enabled)
}

impl Permission {
    fn new(file: Option<PathBuf>) -> Self {
        let text = file
            .as_ref()
            .and_then(|it| std::fs::read_to_string(it).ok());
        let kept: Value = text
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            id: Uuid::new_v4(),
            file,
            // Never without the human.
            is_enabled: kept["is_enabled"].as_bool().unwrap_or(false),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.is_enabled
    }

    /// Fails if this can't be kept for the next time.
    pub fn enable(&mut self, is_enabled: bool, cx: &mut Context<Self>) -> std::io::Result<()> {
        self.is_enabled = is_enabled;
        cx.notify();
        let Some(file) = &self.file else {
            return Ok(());
        };
        let kept = json!({ "is_enabled": is_enabled });
        storage::write(file, &format!("{kept:#}\n"))
    }
}

/// Tells the server whether commands can be run here, now and then again and again. To be
/// called again when this changes: it stops when dropped.
pub fn tell(api: &Arc<dyn Api>, has_changed: bool, cx: &App) -> Task<()> {
    let Some(permission) = permission(cx) else {
        return Task::ready(());
    };
    let (id, is_enabled) = permission.read_with(cx, |it, _| (it.id, it.is_enabled));
    let api = Arc::clone(api);
    let executor = cx.background_executor().clone();
    cx.background_spawn(async move {
        // Failures don't matter: a server of a previous version does not know this, and one
        // that can't be reached is told later.
        if !is_enabled {
            if has_changed {
                let _ = api.withdraw_computer(id);
            }
            return;
        }
        let computer = Computer { system: system() };
        loop {
            let _ = api.offer_computer(id, &computer);
            executor.timer(PRESENCE).await;
        }
    })
}

/// A command that the human is approving, as it is shown to them.
pub struct Approved {
    mission: Uuid,
    command: String,
}

impl Approved {
    /// `None` if this approves no command, or if they are not allowed here.
    pub fn by<'a>(
        mut actions: impl Iterator<Item = &'a Action>,
        mission: &Mission,
        cx: &App,
    ) -> Option<Self> {
        let State::AwaitingApproval {
            request,
            skill,
            input,
        } = &mission.state
        else {
            return None;
        };
        let is_approval = |action: &Action| *action == Action::Approve { request: *request };
        let is_command = skill == RUN_ON_COMPUTER && actions.any(is_approval);
        // The server checks it too, but what could not be read was not really approved.
        let is_allowed = !is_refused(skill, cx) && protocol::unreadable(input).is_none();
        (is_command && is_allowed).then(|| Self {
            mission: mission.id,
            command: input.clone(),
        })
    }

    /// Runs it once the server knows that it is approved, without waiting.
    pub fn start(self, api: Arc<dyn Api>) {
        thread::spawn(move || self.run(&*api, CLAIM));
    }

    fn run(&self, api: &dyn Api, patience: Duration) {
        let start = Instant::now();
        // The agent takes a moment to get there.
        let id = loop {
            if let Ok(Some(id)) = api.claim_command(self.mission, &self.command) {
                break id;
            }
            if start.elapsed() > patience {
                return;
            }
            thread::sleep(CLAIM_PAUSE);
        };
        let outcome = execute(&self.command, TIMEOUT);
        // The agent would wait for nothing otherwise.
        for _ in 0..5 {
            match api.finish_command(id, &outcome) {
                Err(client::Error::Unreachable(_)) => thread::sleep(Duration::from_secs(2)),
                _ => return,
            }
        }
    }
}

/// The system, and what reads commands.
fn system() -> String {
    let (system, shell) = match std::env::consts::OS {
        "macos" => ("macOS", "zsh"),
        "windows" => ("Windows", "PowerShell"),
        "linux" => ("Linux", "sh"),
        other => (other, "sh"),
    };
    [system, shell].join(", ")
}

fn shell(command: &str) -> Command {
    let (program, arguments): (_, &[&str]) = match std::env::consts::OS {
        // As in a terminal: apps know few folders of programs.
        "macos" => ("/bin/zsh", &["-l", "-c"]),
        "windows" => (
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command"],
        ),
        _ => ("/bin/sh", &["-l", "-c"]),
    };
    let mut shell = Command::new(program);
    shell.args(arguments).arg(command).env_clear();
    for name in VARIABLES {
        if let Some(value) = std::env::var_os(name) {
            shell.env(name, value);
        }
    }
    if let Some(home) = dirs::home_dir() {
        shell.current_dir(home);
    }
    #[cfg(unix)]
    {
        // To stop all that it starts.
        std::os::unix::process::CommandExt::process_group(&mut shell, 0);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut shell, CREATE_NO_WINDOW);
    }
    shell
}

/// Stops a command and all that it started.
fn stop(process: &mut Child) {
    let id = process.id();
    let mut killer = if cfg!(windows) {
        let mut killer = Command::new("taskkill");
        killer.args(["/T", "/F", "/PID", &id.to_string()]);
        killer
    } else {
        let mut killer = Command::new("/bin/kill");
        killer.args(["-KILL", "--", &format!("-{id}")]);
        killer
    };
    // The process itself is stopped below anyway.
    let _ = killer.stdout(Stdio::null()).stderr(Stdio::null()).status();
    let _ = process.kill();
    let _ = process.wait();
}

/// What a command prints.
#[derive(Default)]
struct Printed {
    bytes: Vec<u8>,
    is_cut: bool,
}

/// Runs a command and waits for its end.
fn execute(command: &str, timeout: Duration) -> CommandOutcome {
    let failed = |error: std::io::Error| CommandOutcome {
        code: None,
        output: error.to_string(),
        is_cut: false,
    };
    let mut shell = shell(command);
    shell
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut process = match shell.spawn() {
        Ok(process) => process,
        Err(error) => return failed(error),
    };
    let printed = Arc::new(Mutex::new(Printed::default()));
    let (done, all_read) = std::sync::mpsc::channel::<()>();
    let mut outputs: Vec<Box<dyn Read + Send>> = Vec::new();
    outputs.extend(process.stdout.take().map(|it| Box::new(it) as _));
    outputs.extend(process.stderr.take().map(|it| Box::new(it) as _));
    for output in outputs {
        let (printed, done) = (Arc::clone(&printed), done.clone());
        thread::spawn(move || {
            keep(output, &printed);
            drop(done);
        });
    }
    drop(done);

    let start = Instant::now();
    let code = loop {
        match process.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if start.elapsed() < timeout => thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                stop(&mut process);
                break None;
            }
            Err(error) => {
                stop(&mut process);
                return failed(error);
            }
        }
    };
    // Fails once all is read.
    let _ = all_read.recv_timeout(LAST_WORDS);
    let printed = printed.lock().unwrap_or_else(PoisonError::into_inner);
    CommandOutcome {
        code,
        output: String::from_utf8_lossy(&printed.bytes).into_owned(),
        is_cut: printed.is_cut,
    }
}

/// Reads until the end, even what is too long: the command would wait otherwise.
fn keep(mut output: impl Read, printed: &Mutex<Printed>) {
    let mut buffer = [0; 8192];
    while let Ok(count @ 1..) = output.read(&mut buffer) {
        let mut printed = printed.lock().unwrap_or_else(PoisonError::into_inner);
        let left = MAX_OUTPUT - printed.bytes.len();
        printed.is_cut |= count > left;
        printed.bytes.extend_from_slice(&buffer[..count.min(left)]);
    }
}

#[cfg(test)]
mod tests {
    use client::Demo;
    use gpui::TestAppContext;

    use super::*;

    #[cfg(unix)]
    #[test]
    fn commands_give_what_they_print() {
        let run = |command| execute(command, Duration::from_secs(20));
        let outcome = run("echo out; echo err >&2; exit 3");
        assert_eq!(outcome.code, Some(3));
        let mut lines: Vec<_> = outcome.output.lines().collect();
        lines.sort_unstable();
        assert_eq!(lines, ["err", "out"]);
        assert!(!outcome.is_cut);
        // Nothing can be typed.
        assert_eq!(run("cat").code, Some(0));
        // Tests know this, as the app knows its secrets.
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        assert_eq!(run("echo \"[$CARGO_MANIFEST_DIR]\"").output, "[]\n");
        let long = run("head -c 200000 /dev/zero | tr '\\0' a");
        assert!(long.is_cut && long.output.len() == MAX_OUTPUT);
    }

    #[cfg(unix)]
    #[test]
    fn long_commands_are_stopped_with_all_they_started() {
        let file = std::env::temp_dir().join(format!("app-test-{}", Uuid::new_v4()));
        let command = format!(
            "echo before; (sleep 3; touch {}) & sleep 60",
            file.display()
        );
        let start = Instant::now();
        let outcome = execute(&command, Duration::from_secs(1));
        assert!(start.elapsed() < Duration::from_secs(10));
        assert_eq!(outcome.code, None);
        assert_eq!(outcome.output, "before\n");
        thread::sleep(Duration::from_secs(4));
        assert!(!file.exists());
    }

    #[gpui::test]
    fn only_what_is_approved_here_is_run(cx: &mut TestAppContext) {
        let demo = Demo::new();
        let mut mission = demo.colleagues().unwrap()[0].conversation.clone();
        let mut wait_for = |skill: &str, input: &str| {
            mission.state = State::AwaitingApproval {
                request: 7,
                skill: skill.into(),
                input: input.into(),
            };
            mission.clone()
        };
        let command = wait_for(RUN_ON_COMPUTER, "uname -a");
        let hidden = wait_for(RUN_ON_COMPUTER, "ls\u{202e}");
        let other = wait_for("send_mail", "uname -a");
        let folder = std::env::temp_dir().join(format!("app-test-{}", Uuid::new_v4()));
        let file = folder.join("computer.json");

        cx.update(|cx| {
            let approve = Action::Approve { request: 7 };
            let is_run = |action: &Action, mission: &Mission, cx: &App| {
                let approved = Approved::by([action].into_iter(), mission, cx);
                approved.map(|it| it.command)
            };
            // Neither in the demo, nor until the human allows it.
            assert_eq!(is_run(&approve, &command, cx), None);
            init(Some(file.clone()), cx);
            assert_eq!(is_run(&approve, &command, cx), None);
            assert!(is_refused(RUN_ON_COMPUTER, cx) && !is_refused("send_mail", cx));

            let permission = permission(cx).unwrap();
            permission.update(cx, |it, cx| it.enable(true, cx)).unwrap();
            assert!(!is_refused(RUN_ON_COMPUTER, cx));
            let run = is_run(&approve, &command, cx);
            assert_eq!(run.as_deref(), Some("uname -a"));
            assert_eq!(is_run(&Action::Approve { request: 6 }, &command, cx), None);
            let reason = "no".into();
            let deny = Action::Deny { request: 7, reason };
            assert_eq!(is_run(&deny, &command, cx), None);
            assert_eq!(is_run(&approve, &hidden, cx), None);
            assert_eq!(is_run(&approve, &other, cx), None);
        });
        assert!(Permission::new(Some(file)).is_enabled);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_is_run_unless_the_server_waits_for_it() {
        let file = std::env::temp_dir().join(format!("app-test-{}", Uuid::new_v4()));
        let approved = Approved {
            mission: Uuid::new_v4(),
            command: format!("touch {}", file.display()),
        };
        approved.run(&Demo::empty(), Duration::ZERO);
        assert!(!file.exists());
    }
}
