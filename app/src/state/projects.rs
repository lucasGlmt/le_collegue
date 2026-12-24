use std::sync::Arc;

use client::Api;
use gpui::{Context, Task};

use super::ask;

/// The names of projects, to refer to them.
pub struct Projects {
    api: Arc<dyn Api>,
    names: Vec<String>,
    /// Stops when dropped.
    refresh: Option<Task<()>>,
}

impl Projects {
    pub fn new(api: Arc<dyn Api>) -> Self {
        Self {
            api,
            names: Vec::new(),
            refresh: None,
        }
    }

    /// The latest active first.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Asks them again. What is already known stays if this fails.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let asked = ask(&self.api, cx, |api| api.projects());
        self.refresh = Some(cx.spawn(async move |this, cx| {
            if let Ok(projects) = asked.await {
                // Fails if the screen was closed.
                let _ = this.update(cx, |this, cx| {
                    this.names = projects.into_iter().map(|project| project.name).collect();
                    cx.notify();
                });
            }
        }));
    }
}
