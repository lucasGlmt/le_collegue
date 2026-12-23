//! An agent with a one-off mission: look at the current directory.
//!
//! Run it with `cargo run -p llm --example agent`. It uses Mistral by default:
//! see `llm::from_env` for the environment variables to set, in the shell or in
//! a `.env` file copied from `.env.example`. The names of the files in the
//! current directory are sent to the provider.

mod common;

use engine::{BoxError, Colleague, Engine};
use llm::LlmBrain;

fn main() -> Result<(), BoxError> {
    common::load_env()?;

    let mission = common::active_mission(
        &Colleague::new("Ada")?,
        "Regarde les fichiers du projet et dis en une phrase de quel type de projet il s'agit.",
    )?;
    let engine = Engine::new(mission, LlmBrain::new(llm::from_env()?))?
        .with_skill(common::ListFiles(".".into()))?;
    common::run(engine, |_| Ok(()))
}
