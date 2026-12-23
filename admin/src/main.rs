//! Starts the administration app. See the README for its settings.

use std::error::Error;
use std::process::ExitCode;

use admin::Config;
use tokio::net::TcpListener;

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

    let config = Config::from_env()?;
    let router = admin::router(&config)?;
    let listener = TcpListener::bind(config.address).await?;

    tracing::info!("administration: http://{}", config.address);
    axum::serve(listener, router)
        .with_graceful_shutdown(server::stop_signal())
        .await?;
    Ok(())
}
