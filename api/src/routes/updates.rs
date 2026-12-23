use std::convert::Infallible;
use std::future::ready;

use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::stream::{self, Stream, StreamExt};
use protocol::Update;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::Shared;

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(routes!(watch))
}

/// Watch what changes
///
/// Server-sent events: the connection stays open, and tells what to read again
/// as soon as it changes. Each event holds an `Update`, as JSON.
#[utoipa::path(
    get,
    path = "/",
    tag = "updates",
    operation_id = "watch_updates",
    responses((status = OK, body = Update, content_type = "text/event-stream"))
)]
async fn watch(
    State(supervisor): State<Shared>,
) -> (
    [(&'static str, &'static str); 1],
    Sse<impl Stream<Item = Result<Event, Infallible>>>,
) {
    // Subscribed before the client reads anything, so that nothing is missed.
    let updates = stream::once(ready(Update::Everything)).chain(changes(supervisor.subscribe()));
    let events = updates.map(|update| {
        let data = serde_json::to_string(&update).expect("updates are valid JSON");
        Ok(Event::default().data(data))
    });
    // Some proxies would hold them back.
    let headers = [("x-accel-buffering", "no")];
    (headers, Sse::new(events).keep_alive(KeepAlive::default()))
}

fn changes(receiver: Option<Receiver<Update>>) -> impl Stream<Item = Update> {
    stream::unfold(receiver, async |receiver| {
        let mut receiver = receiver?;
        let update = match receiver.recv().await {
            Ok(update) => update,
            // The client is too slow, and missed some.
            Err(RecvError::Lagged(_)) => Update::Everything,
            Err(RecvError::Closed) => return None,
        };
        Some((update, Some(receiver)))
    })
}
