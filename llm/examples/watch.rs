//! An agent with an ongoing mission: watch a directory, and tell when a file
//! appears or disappears. It sleeps between checks and never ends by itself:
//! stop it with Ctrl+C.
//!
//! It is saved in `.le_collegue/`, so that it resumes when run again on the same
//! directory, and notices what changed in between. Delete its file to start over.
//!
//! Run it with `cargo run -p llm --example watch -- <directory>`. It is
//! configured like the `agent` example. The names of the files in the directory
//! are sent to the provider, which is called a few times per check.

mod common;

use std::path::PathBuf;

use engine::{BoxError, Engine, Mission, Skill, Snapshot};
use llm::LlmBrain;

/// Prints a message. A real skill would send an email or a notification.
struct Notify;

impl Skill for Notify {
    fn name(&self) -> &str {
        "notify"
    }

    fn description(&self) -> &str {
        "Sends a short message to the human, without waiting for an answer. \
         The input is the message."
    }

    fn requires_approval(&self) -> bool {
        false
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        println!("\n>>> {input}\n");
        Ok("message sent".into())
    }
}

fn main() -> Result<(), BoxError> {
    let directory: PathBuf = std::env::args_os()
        .nth(1)
        .ok_or("usage: cargo run -p llm --example watch -- <directory>")?
        .into();
    if !directory.is_dir() {
        return Err(format!("{} is not a directory", directory.display()).into());
    }
    common::load_env()?;

    // One file per watched directory, named after its full path.
    let directory = directory.canonicalize()?;
    let name = directory
        .to_string_lossy()
        .replace(|c: char| !c.is_alphanumeric(), "_");
    let file = PathBuf::from(format!(".le_collegue/watch{name}.json"));

    let brain = LlmBrain::new(llm::from_env()?);
    let engine = match Snapshot::load(&file)? {
        Some(snapshot) => {
            println!("Resuming from {}", file.display());
            Engine::restore(snapshot, brain)
        }
        None => {
            println!("Saving to {}", file.display());
            Engine::new(new_mission()?, brain)?
        }
    };
    let engine = engine
        .with_skill(common::ListFiles(directory))?
        .with_skill(Notify)?;
    common::run(engine, Some(&file))
}

fn new_mission() -> Result<Mission, BoxError> {
    common::active_mission(
        "Surveille le dossier : vérifie son contenu toutes les minutes, et préviens-moi quand un \
         fichier apparaît ou disparaît. Ne m'envoie rien quand rien n'a changé.",
    )
}
