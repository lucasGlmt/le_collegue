//! An agent with an ongoing mission: watch a directory, and tell when a file
//! appears or disappears. It sleeps between checks and never ends by itself:
//! stop it with Ctrl+C.
//!
//! It is saved in `.le_collegue/agents.db`, so that it resumes when run again on the same
//! directory, and notices what changed in between. Delete this database to start over.
//!
//! Run it with `cargo run -p llm --example watch -- <directory>`. It is
//! configured like the `agent` example. The path of the directory and the names of
//! its files are sent to the provider, which is called a few times per check.

mod common;

use std::path::PathBuf;

use engine::{BoxError, Colleague, Engine, Skill};
use llm::LlmBrain;
use store::Store;

const DATABASE: &str = ".le_collegue/agents.db";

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

    let directory = directory.canonicalize()?;
    let objective = format!(
        "Surveille le dossier {} : vérifie son contenu toutes les minutes, et préviens-moi quand \
         un fichier apparaît ou disparaît. Ne m'envoie rien quand rien n'a changé.",
        directory.display()
    );

    let mut store = Store::open(DATABASE)?;
    let brain = LlmBrain::new(llm::from_env()?);
    // The objective names the directory, so it identifies the mission.
    let known = store
        .missions()?
        .into_iter()
        .find(|overview| overview.mission.objective() == objective);
    let snapshot = match known {
        Some(overview) => store.load(overview.mission.id())?,
        None => None,
    };
    let engine = match snapshot {
        Some(snapshot) => {
            println!("Resuming from {DATABASE}");
            Engine::restore(snapshot, brain)
        }
        None => {
            println!("Saving to {DATABASE}");
            let ada = match store.colleagues()?.into_iter().next() {
                Some(colleague) => colleague,
                None => Colleague::new("Ada")?,
            };
            store.save_colleague(&ada)?;
            Engine::new(common::active_mission(&ada, &objective)?, brain)?
        }
    };

    let engine = engine
        .with_skill(common::ListFiles(directory))?
        .with_skill(Notify)?;
    common::run(engine, |engine| Ok(store.save(&engine.snapshot())?))
}
