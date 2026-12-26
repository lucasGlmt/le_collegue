//! Core domain of *Le collègue*, a proactive AI agent.
//!
//! A proactive agent acts without being asked, guided by its mission:
//!
//! - a [`Colleague`] is the agent itself;
//! - a [`Mission`] is an objective given to it, with a guarded lifecycle;
//! - a [`Skill`] is something it can do;
//! - a [`Brain`] decides what to do next;
//! - a [`Watch`] looks for what it can react to;
//! - an [`Engine`] ties them together: it wakes up, asks the brain, runs skills,
//!   logs everything in a journal and goes back to sleep;
//! - a [`Sprint`] shows the steps of a long task to the human;
//! - a [`Promise`] wakes it up in time for what it told the human;
//! - a [`Project`] gathers what several agents do, and tells who did what;
//! - a [review] gives a second look at what an agent made;
//! - a [`Memory`] holds the notes it always keeps in mind;
//! - a [`Snapshot`] saves an engine, to resume it after a restart.
//!
//! The engine is synchronous and has no LLM built in: plug one in by
//! implementing [`Brain`], or use the `llm` crate. See `examples/inbox.rs` for a complete agent.
//!
//! # Mission lifecycle
//!
//! ```
//! use engine::{Colleague, Mission, MissionStatus};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let ada = Colleague::new("Ada")?;
//! let mut mission = Mission::new(ada.id(), "Keep the changelog up to date")?;
//!
//! mission.submit()?;
//! mission.activate()?;
//! assert_eq!(mission.status(), MissionStatus::Active);
//!
//! mission.complete()?;
//! assert!(mission.status().is_terminal());
//! # Ok(())
//! # }
//! ```

#![warn(missing_docs)]

pub mod brain;
pub mod colleague;
mod engine;
pub mod journal;
pub mod memory;
pub mod mission;
pub mod project;
pub mod promise;
pub mod review;
pub mod skill;
pub mod snapshot;
pub mod sprint;
pub mod watch;

pub use brain::{Brain, Context, Decision, MissionBrief, Reply};
pub use colleague::{Colleague, ColleagueError, MAX_INSTRUCTIONS};
pub use engine::{Engine, EngineError, Limits, MAX_MESSAGE, State, check_message};
pub use journal::{Channel, Entry, Event, Report};
pub use memory::{Author, Memory, MemoryError, Note};
pub use mission::{Mission, MissionError, MissionStatus};
pub use project::{Activity, Member, OpenProject, Project, ProjectError};
pub use promise::{Promise, PromiseChange, PromiseError};
pub use skill::{Skill, SkillInfo};
pub use snapshot::Snapshot;
pub use sprint::{Sprint, SprintError, Step, StepStatus};
pub use watch::{News, SignalInfo, Watch};

/// Any error, as returned by skills and brains.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
