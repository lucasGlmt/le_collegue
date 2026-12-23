//! Starts the administration app. See the README for its settings.

use std::error::Error;
use std::process::ExitCode;

use admin::Config;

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

async fn run() -> Result<(), Box<dyn Error>> {
    server::load_env()?;
    tracing_subscriber::fmt().init();
    Ok(admin::serve(&Config::from_env()?).await?)
}
