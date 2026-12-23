//! What the servers of the project have in common.
//!
//! They do not encrypt anything, so by default they can only be reached from this
//! machine: see [`listen_address`] and [`only_local_hosts`].

#![warn(missing_docs)]

mod local;
mod secret;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

pub use local::{
    AddressError, connect_address, forbidden_host, is_local_host, listen_address, local_address,
    only_local_hosts, requested_host,
};
pub use secret::{Secret, SecretError};

/// Loads the `.env` file, if there is one. Variables that are already set win
/// over it.
///
/// # Errors
///
/// If the file is invalid.
pub fn load_env() -> Result<(), dotenvy::Error> {
    match dotenvy::dotenv() {
        Err(error) if !error.not_found() => Err(error),
        _ => Ok(()),
    }
}

/// Waits for Ctrl+C or a request to terminate.
///
/// # Panics
///
/// If the system does not support signals.
pub async fn stop_signal() {
    use tokio::signal::unix::{SignalKind, signal};

    let mut terminate = signal(SignalKind::terminate()).expect("signals are supported");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}

/// An error answered as JSON: a stable code for programs, and a message for
/// humans.
pub fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "code": code, "message": message }))).into_response()
}
