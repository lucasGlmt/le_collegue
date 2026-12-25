//! Agents that follow a script, instead of asking an LLM.
#![allow(dead_code)] // Each test file uses a part of it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use api::{AgentFactory, Meter, Supervisor};
use engine::{BoxError, Brain, Context, Decision, Mission, Skill};
use protocol::{Price, Setup};
use store::{Expense, Store};
use uuid::Uuid;

/// What each decision costs, in millionths of a dollar.
pub const COST: u64 = 100;

pub type Script = fn(&Context<'_>) -> Decision;

struct Scripted(Script, Meter);

impl Brain for Scripted {
    fn decide(&mut self, context: &Context<'_>) -> Result<Decision, BoxError> {
        (self.1)(Expense {
            model: "scripted".into(),
            input: 10,
            cached_input: 0,
            output: 1,
            cost: Some(COST * 1_000),
        });
        Ok(self.0(context))
    }
}

/// Returns its input. Needs an approval.
struct Send;

impl Skill for Send {
    fn name(&self) -> &str {
        "send"
    }

    fn description(&self) -> &str {
        "Sends its input."
    }

    fn requires_approval(&self) -> bool {
        true
    }

    fn run(&mut self, input: &str) -> Result<String, BoxError> {
        Ok(input.into())
    }
}

pub struct Factory(pub Script);

impl AgentFactory for Factory {
    fn brain(&self, _: Option<&str>, meter: Meter) -> Result<Box<dyn Brain>, BoxError> {
        Ok(Box::new(Scripted(self.0, meter)))
    }

    fn file(&self, path: &str) -> Result<Vec<u8>, BoxError> {
        match path {
            "a & b.pdf" => Ok(b"%PDF-".to_vec()),
            _ => Err("it does not exist".into()),
        }
    }

    fn setup(&self) -> Setup {
        Setup {
            price: Some(Price {
                input: 1,
                output: 1,
            }),
            ..Setup::default()
        }
    }

    fn skills(&self, _: &Mission) -> Vec<Box<dyn Skill>> {
        vec![Box::new(Send)]
    }
}

/// Sleeps for an hour, again and again.
pub fn sleep(context: &Context<'_>) -> Decision {
    Decision::SleepUntil(context.now + Duration::from_secs(3600))
}

/// Asks to send "hello", then a question, then completes.
pub fn send_ask_complete(context: &Context<'_>) -> Decision {
    let replies = context
        .journal
        .iter()
        .filter(|entry| {
            matches!(
                entry.event,
                engine::Event::SkillSucceeded { .. }
                    | engine::Event::ApprovalDenied { .. }
                    | engine::Event::HumanAnswered { .. }
            )
        })
        .count();
    match replies {
        0 => Decision::UseSkill {
            skill: "send".into(),
            input: "hello".into(),
        },
        1 => Decision::AskHuman {
            question: "Again?".into(),
        },
        _ => Decision::Complete {
            summary: "done".into(),
        },
    }
}

/// A database deleted at the end of the test.
pub struct Database(PathBuf);

impl Database {
    pub fn new() -> Self {
        Self(std::env::temp_dir().join(format!("api-test-{}", Uuid::new_v4())))
    }

    pub fn store(&self) -> Store {
        Store::open(self.0.join("agents.db")).unwrap()
    }

    pub fn start(&self, script: Script) -> Arc<Supervisor> {
        Supervisor::start(self.store(), Factory(script)).unwrap()
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Agents act in their own thread: waits until `get` returns something.
#[track_caller]
pub fn eventually<T>(mut get: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(value) = get() {
            return value;
        }
        assert!(Instant::now() < deadline, "it never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}
