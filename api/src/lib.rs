//! Runs agents and administers them over HTTP.
//!
//! The crate has two layers:
//!
//! - [`Supervisor`] runs one agent per mission and saves them. It knows nothing
//!   about HTTP, and gets brains and skills from an [`AgentFactory`];
//! - [`router`] exposes it as a JSON API, documented with OpenAPI.
//!
//! # Security
//!
//! There is no authentication: the API must only be reachable from this
//! machine. [`Config`] refuses any other address, and requests whose `Host` is
//! not local are rejected, so that websites can't reach it through a browser.

#![warn(missing_docs)]

mod config;
mod factory;
mod routes;
mod supervisor;

pub use config::{Config, ConfigError};
pub use factory::LlmFactory;
pub use routes::router;
pub use supervisor::{Action, AgentFactory, MissionView, Supervisor, SupervisorError};
