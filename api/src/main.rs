//! Starts the API. See the README for its settings.

use std::ffi::OsString;
use std::fs::{self, File};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use api::{AgentFactory, Config, LlmFactory, Supervisor};
use engine::BoxError;
use skills::files::Workspace;
use skills::web::Web;
use store::Store;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};

/// How long to wait for agents when stopping. After that, a step may be lost.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);

#[tokio::main]
async fn main() -> Result<(), BoxError> {
    // The file is optional, and variables set in the shell win over it.
    match dotenvy::dotenv() {
        Err(error) if !error.not_found() => return Err(error.into()),
        _ => {}
    }
    tracing_subscriber::fmt().init();

    let config = Config::from_env()?;
    let factory = LlmFactory {
        workspace: Workspace::open(&config.workspace)?,
        web: Web::new(&config.web_sites)?,
    };
    // Fails now rather than at the first mission if the LLM is not set up.
    factory.brain()?;
    let _lock = lock(&config.database)?;
    let listener = TcpListener::bind(config.address).await?;
    let supervisor = Arc::new(Supervisor::start(Store::open(&config.database)?, factory)?);

    tracing::info!("documentation: http://{}/docs", config.address);
    let server = axum::serve(listener, api::router(Arc::clone(&supervisor)));
    // Agents are stopped first, so that no request waits for them.
    server
        .with_graceful_shutdown(async move {
            stop_signal().await;
            tracing::info!("stopping");
            let stopped = tokio::task::spawn_blocking(move || supervisor.stop(STOP_TIMEOUT)).await;
            if !matches!(stopped, Ok(true)) {
                tracing::warn!("some agents are still busy: stopping anyway");
                std::process::exit(1);
            }
        })
        .await?;
    Ok(())
}

/// Makes sure that only one API uses the database: otherwise, each mission would
/// be carried out twice. The lock lasts until the file is dropped.
fn lock(database: &Path) -> Result<File, BoxError> {
    if let Some(directory) = database.parent() {
        fs::create_dir_all(directory)?;
    }
    let mut path = OsString::from(database);
    path.push(".lock");
    let file = File::create(path)?;
    file.try_lock()
        .map_err(|error| format!("{} is used by another API: {error}", database.display()))?;
    Ok(file)
}

/// Waits for Ctrl+C or a request to terminate.
async fn stop_signal() {
    let mut terminate = signal(SignalKind::terminate()).expect("signals are supported");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}
