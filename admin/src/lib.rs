//! The administration app: serves the web app, and gives it access to the API.
//!
//! ```text
//! browser ──(session cookie)──> admin ──(token)──> api
//! ```
//!
//! The browser never knows the token of the API: it opens a session with a
//! password, and this server adds the token to its requests.

#![warn(missing_docs)]

mod config;
mod proxy;
mod routes;
mod serve;
mod sessions;

pub use config::{Config, ConfigError};
pub use routes::router;
pub use serve::serve;
