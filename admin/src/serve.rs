use std::io;

use tokio::net::TcpListener;

use crate::{Config, router};

/// Serves the app until the program is asked to stop.
///
/// # Errors
///
/// If the web app is not built, or if the address can't be used.
pub async fn serve(config: &Config) -> io::Result<()> {
    let router = router(config)?;
    let listener = TcpListener::bind(config.address).await?;

    tracing::info!("administration: http://{}", config.address);
    axum::serve(listener, router)
        .with_graceful_shutdown(server::stop_signal())
        .await
}
