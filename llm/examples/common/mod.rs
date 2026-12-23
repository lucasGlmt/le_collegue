//! What the examples have in common.

use std::io::{self, Write};
use std::path::PathBuf;
use std::thread;
use std::time::SystemTime;

use engine::{BoxError, Colleague, Engine, Entry, Event, Mission, Skill, State};

/// Lists the content of a directory.
pub struct ListFiles(pub PathBuf);

impl Skill for ListFiles {
    fn name(&self) -> &str {
        "list_files"
    }

    fn description(&self) -> &str {
        "Lists the files and folders currently in the directory. Takes no input."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, _input: &str) -> Result<String, BoxError> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&self.0)? {
            names.push(entry?.file_name().to_string_lossy().into_owned());
        }
        names.sort();

        Ok(if names.is_empty() {
            "(empty directory)".into()
        } else {
            names.join("\n")
        })
    }
}

/// Loads the `.env` file, if there is one. Variables set in the shell win.
pub fn load_env() -> Result<(), dotenvy::Error> {
    match dotenvy::dotenv() {
        Err(error) if !error.not_found() => Err(error),
        _ => Ok(()),
    }
}

/// Creates a mission that is ready to run.
pub fn active_mission(colleague: &Colleague, objective: &str) -> Result<Mission, BoxError> {
    let mut mission = Mission::new(colleague.id(), objective)?;
    mission.submit()?;
    mission.activate()?;
    Ok(mission)
}

/// Runs the mission in real time until it is over, printing what happens and
/// asking the human when needed. `save` is called each time something happens.
pub fn run(
    mut engine: Engine,
    mut save: impl FnMut(&Engine) -> Result<(), BoxError>,
) -> Result<(), BoxError> {
    let mut shown = engine.journal().len();
    let mut record = |engine: &Engine| -> Result<(), BoxError> {
        save(engine)?;
        engine.journal()[shown..].iter().for_each(print);
        shown = engine.journal().len();
        Ok(())
    };

    loop {
        match engine.tick_with(SystemTime::now(), &mut record)? {
            State::Ready => {}
            State::Sleeping { until } => {
                thread::sleep(until.duration_since(SystemTime::now()).unwrap_or_default());
            }
            State::AwaitingAnswer { question } => {
                let answer = prompt(&question)?;
                engine.answer(SystemTime::now(), answer)?;
                record(&engine)?;
            }
            State::AwaitingApproval { skill, input } => {
                if prompt(&format!("Run {skill} with {input:?}? [y/N]"))? == "y" {
                    engine.approve(SystemTime::now())?;
                } else {
                    engine.deny(SystemTime::now(), "refused by the human")?;
                }
                record(&engine)?;
            }
            // Nobody can write to these agents.
            State::Idle | State::Unassigned => return Ok(()),
            State::Inactive(status) => {
                println!("The mission is {status}.");
                return Ok(());
            }
        }
    }
}

fn print(entry: &Entry) {
    match &entry.event {
        Event::Slept { until } => {
            let seconds = until.duration_since(entry.at).unwrap_or_default().as_secs();
            println!("Slept {{ for: {seconds}s }}");
        }
        event => println!("{event:?}"),
    }
}

fn prompt(question: &str) -> io::Result<String> {
    print!("{question} ");
    io::stdout().flush()?;
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(line.trim().to_owned())
}
