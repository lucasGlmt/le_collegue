//! Starts the API. See the README for its settings.
//!
//! With the argument `health`, checks instead that it answers.

use std::process::ExitCode;

use api::Config;
use engine::BoxError;

#[tokio::main]
async fn main() -> ExitCode {
    let result = match std::env::args().nth(1).as_deref() {
        None => run().await,
        Some("health") => api::check_health(),
        Some(other) => Err(format!("unknown argument: {other}").into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), BoxError> {
    server::load_env()?;
    tracing_subscriber::fmt().init();
    api::serve(Config::from_env()?).await
}
