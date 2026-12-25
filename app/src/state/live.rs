use std::sync::Arc;
use std::thread;
use std::time::Duration;

use async_channel::Sender;
use client::Api;
use gpui::{Context, EventEmitter};
use protocol::Update;

/// Delay before connecting again.
const RETRY: Duration = Duration::from_secs(3);

/// Emits what changes, as the API tells it.
pub struct Live(());

impl EventEmitter<Update> for Live {}

impl Live {
    pub fn new(api: Arc<dyn Api>, cx: &mut Context<Self>) -> Self {
        let (sender, updates) = async_channel::unbounded();
        // Tests have a simulated scheduler, that real threads must not wake.
        if !cfg!(test) {
            // Not a background task, as it would keep one of their threads.
            thread::spawn(move || follow(&*api, &sender));
        }

        cx.spawn(async move |this, cx| {
            while let Ok(update) = updates.recv().await {
                if this.update(cx, |_, cx| cx.emit(update)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self(())
    }

    /// Only emits what tests ask.
    #[cfg(test)]
    pub fn silent() -> Self {
        Self(())
    }
}

/// Connects again and again, until nobody listens.
fn follow(api: &dyn Api, sender: &Sender<Update>) {
    loop {
        if let Ok(updates) = api.updates() {
            for update in updates {
                if sender.send_blocking(update).is_err() {
                    return;
                }
            }
        }
        // Asking the API again shows why it can't be reached.
        if sender.send_blocking(Update::Everything).is_err() {
            return;
        }
        thread::sleep(RETRY);
    }
}

#[cfg(test)]
mod tests {
    use client::{Demo, Http};

    use super::*;

    #[test]
    fn updates_are_followed() {
        let demo = Arc::new(Demo::empty());
        let (sender, updates) = async_channel::unbounded();
        let api = Arc::clone(&demo);
        thread::spawn(move || follow(&*api, &sender));

        assert_eq!(updates.recv_blocking(), Ok(Update::Everything));
        let id = demo
            .create_colleague("Ada", "", None)
            .unwrap()
            .conversation
            .id;
        assert_eq!(updates.recv_blocking(), Ok(Update::Everything));
        demo.act(id, &protocol::Action::Pause).unwrap();
        assert_eq!(updates.recv_blocking(), Ok(Update::Mission { id }));
    }

    #[test]
    fn lost_connection_is_tried_again() {
        let nobody = Http::new("127.0.0.1:1", "token").unwrap();
        let (sender, updates) = async_channel::unbounded();
        thread::spawn(move || follow(&nobody, &sender));
        for _ in 0..2 {
            assert_eq!(updates.recv_blocking(), Ok(Update::Everything));
        }
    }
}
