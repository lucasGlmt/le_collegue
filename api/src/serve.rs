use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use engine::BoxError;
use jiff::ZonedDateTime;
use skills::files::Workspace;
use skills::mail::Account as MailAccount;
use skills::script::Scripts;
use skills::web::Web;
use store::{Account, Store, StoreError};
use tokio::net::TcpListener;

use crate::{AgentFactory, Config, LlmFactory, Supervisor, router};

/// How often to look whether the database must be copied: once a day, but sleeping for a whole
/// day would skip some.
const BACKUP_PAUSE: Duration = Duration::from_secs(60 * 60);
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
        others: llm.others(),
        llm,
        workspace: Workspace::open(&config.workspace)?,
        scripts: Scripts::new(std::env::current_exe()?, config.workspace.canonicalize()?),
        web: Web::new(&config.web_sites)?,
        web_sites: config.web_sites,
    };
    // Fails now rather than at the first mission if the LLM is not set up.
    factory.brain(None, Box::new(|_| {}))?;
    let _lock = lock(&config.database)?;
    let listener = TcpListener::bind(config.address).await?;
    let mut store = Store::open(&config.database)?;
    if let Some(account) = config.mail {
        import_mail(&mut store, account)?;
    }
    let supervisor = Supervisor::start(store, factory)?;
    // Ends with the program: a copy that is interrupted is made again.
    tokio::spawn(back_up_every_day(config.database));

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

/// Copies the database every day, as soon as the server runs. Failures are only logged.
async fn back_up_every_day(database: PathBuf) {
    loop {
        let path = database.clone();
        let day = ZonedDateTime::now().date().to_string();
        let copied = tokio::task::spawn_blocking(move || store::back_up(&path, &day)).await;
        match copied {
            Ok(Ok(Some(copy))) => tracing::info!(copy = %copy.display(), "database backed up"),
            Ok(Ok(None)) => {}
            Ok(Err(error)) => tracing::error!(%error, "can't back up the database"),
            Err(error) => tracing::error!(%error, "can't back up the database"),
        }
        tokio::time::sleep(BACKUP_PAUSE).await;
    }
}

/// Turns the mail account of the environment, as in previous versions, into one of the
/// plugin. This is done once: it is then changed or removed from the app.
fn import_mail(store: &mut Store, mail: MailAccount) -> Result<(), StoreError> {
    /// Where the server keeps its own values, among those of plugins.
    const SERVER: &str = "server";
    const DONE: &str = "mail-imported";

    if store.plugin_state(SERVER, DONE)?.is_some() {
        tracing::info!("MAIL_* variables are not used anymore: mails are set up in the app");
        return Ok(());
    }
    let id = "mail";
    if store.accounts()?.iter().all(|account| account.id != id) {
        let account = Account {
            id: id.into(),
            plugin: id.into(),
            name: String::new(),
            access: None,
        };
        let mut settings = BTreeMap::from([
            ("address".to_owned(), mail.address.clone()),
            ("password".to_owned(), mail.password),
            ("imap".to_owned(), mail.imap),
            ("smtp".to_owned(), mail.smtp),
        ]);
        if mail.user != mail.address {
            settings.insert("user".into(), mail.user);
        }
        store.save_account(&account, Some(&settings))?;
        // Mails received meanwhile are still told.
        if let Some(position) = store.plugin_state(SERVER, "new_mail")? {
            store.save_plugin_state(id, "signal-new_mail", &position)?;
        }
    }
    store.save_plugin_state(SERVER, DONE, "true")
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

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn mail_variables_are_imported_once() {
        let directory = std::env::temp_dir().join(format!("api-test-{}", Uuid::new_v4()));
        let mut store = Store::open(directory.join("api.db")).unwrap();
        let mail = |user: &str| MailAccount {
            address: "ada@example.com".into(),
            user: user.into(),
            password: "secret".into(),
            imap: "imap.example.com".into(),
            smtp: "smtp.example.com:587".into(),
        };
        store
            .save_plugin_state("server", "new_mail", "17-5")
            .unwrap();
        import_mail(&mut store, mail("ada")).unwrap();
        let settings = store.account_settings("mail").unwrap();
        assert_eq!((settings["user"].as_str(), settings.len()), ("ada", 5));
        let position = store.plugin_state("mail", "signal-new_mail").unwrap();
        assert_eq!(position.as_deref(), Some("17-5"));

        // What is done in the app is not undone.
        store.delete_account("mail").unwrap();
        import_mail(&mut store, mail("ada")).unwrap();
        assert!(store.accounts().unwrap().is_empty());
        drop(store);
        let _ = fs::remove_dir_all(&directory);
    }
}
