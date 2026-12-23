use std::ffi::OsString;
use std::fs::{self, File};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use engine::BoxError;
use skills::files::Workspace;
use skills::mail::Mail;
use skills::web::Web;
use store::Store;
use tokio::net::TcpListener;

use crate::{AgentFactory, Config, LlmFactory, Supervisor, router};

/// How long to wait for agents when stopping. After that, a step may be lost.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);

/// Runs agents and the API until the program is asked to stop.
///
/// If agents are still busy long after that, this ends the program.
///
/// # Errors
///
/// If something in the settings can't be used, such as the database, the address
/// or the LLM, which has its own variables.
pub async fn serve(config: Config) -> Result<(), BoxError> {
    let llm = llm::Settings::from_env()?;
    if llm.price.is_none() {
        tracing::warn!(
            model = llm.model,
            "unknown price: spending is neither counted nor limited. \
             Set LLM_INPUT_PRICE and LLM_OUTPUT_PRICE"
        );
    }
    let factory = LlmFactory {
        llm,
        mail_address: config.mail.as_ref().map(|account| account.address.clone()),
        workspace: Workspace::open(&config.workspace)?,
        web: Web::new(&config.web_sites)?,
        mail: config.mail.map(Mail::new).transpose()?,
        web_sites: config.web_sites,
    };
    // Fails now rather than at the first mission if the LLM is not set up.
    factory.brain(Box::new(|_| {}))?;
    let _lock = lock(&config.database)?;
    let listener = TcpListener::bind(config.address).await?;
    let supervisor = Supervisor::start(Store::open(&config.database)?, factory)?;

    tracing::info!("documentation: http://{}/docs", config.address);
    let app = axum::serve(
        listener,
        router(Arc::clone(&supervisor), config.token, config.host),
    );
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
