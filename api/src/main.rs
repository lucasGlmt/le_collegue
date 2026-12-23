//! Starts the API. See the README for its settings.

use std::ffi::OsString;
use std::fs::{self, File};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use api::{AgentFactory, Config, LlmFactory, Supervisor};
use engine::BoxError;
use skills::files::Workspace;
use skills::mail::Mail;
use skills::web::Web;
use store::Store;
use tokio::net::TcpListener;

/// How long to wait for agents when stopping. After that, a step may be lost.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);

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

    let config = Config::from_env()?;
    let factory = LlmFactory {
        workspace: Workspace::open(&config.workspace)?,
        web: Web::new(&config.web_sites)?,
        mail: config.mail.map(Mail::new).transpose()?,
    };
    // Fails now rather than at the first mission if the LLM is not set up.
    factory.brain()?;
    let _lock = lock(&config.database)?;
    let listener = TcpListener::bind(config.address).await?;
    let supervisor = Arc::new(Supervisor::start(Store::open(&config.database)?, factory)?);

    tracing::info!("documentation: http://{}/docs", config.address);
    let app = axum::serve(listener, api::router(Arc::clone(&supervisor), config.token));
    // Agents are stopped first, so that no request waits for them.
    app.with_graceful_shutdown(async move {
        server::stop_signal().await;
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
