//! Starts the API. See the README for its settings.

use std::process::ExitCode;

use api::Config;
use engine::BoxError;

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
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
