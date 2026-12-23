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
//! Clients must send a secret token, except to read the documentation. As
//! nothing is encrypted, the API must also only be reachable from this machine:
//! [`Config`] refuses any other address unless told otherwise, and requests whose `Host` is not local
//! are rejected.

#![warn(missing_docs)]

mod config;
mod factory;
mod routes;
mod serve;
mod supervisor;

pub use config::{Config, ConfigError};
pub use factory::LlmFactory;
pub use routes::{openapi, router};
pub use serve::serve;
pub use supervisor::{
    Action, AgentFactory, ColleagueView, MissionView, Supervisor, SupervisorError,
};
