use std::sync::Arc;

use client::{Api, Error};
use gpui::{Context, Entity, Task};
use protocol::{Activity, Folder, Project};

use super::{Live, ask};

/// Most activities of a project shown, the latest ones.
const MAX_ACTIVITIES: usize = 200;

/// The folder of the workspace that the human looks at, kept up to date.
pub struct Explorer {
    api: Arc<dyn Api>,
    /// The one that is asked. It is known only later.
    path: String,
    /// What is shown, `None` until something is known.
    known: Option<View>,
    error: Option<Error>,
    /// Asks the folder again.
    wake: async_channel::Sender<()>,
    /// Stops when dropped.
    _refresh: Task<()>,
}

pub struct View {
    pub folder: Folder,
    /// What was done in the project whose folder this is, the latest first.
    pub history: Option<Vec<Activity>>,
}

impl View {
    /// The project whose folder this is, not one of those inside it.
    pub fn project(&self) -> Option<&Project> {
        project(&self.folder)
    }
}

fn project(folder: &Folder) -> Option<&Project> {
    let project = folder.project.as_ref();
    project.filter(|project| project.folder.as_deref() == Some(&folder.path))
}

fn look(api: &dyn Api, path: &str) -> Result<View, Error> {
    let folder = api.folder(path)?;
    let history = project(&folder).map(|project| latest(api, project));
    Ok(View {
        history: history.transpose()?,
        folder,
    })
}

fn latest(api: &dyn Api, project: &Project) -> Result<Vec<Activity>, Error> {
    let mut activities = Vec::new();
    let mut from = Some(project.history_len.saturating_sub(MAX_ACTIVITIES));
    // It may grow meanwhile, but not for ever.
    while let Some(start) = from.filter(|_| activities.len() < 2 * MAX_ACTIVITIES) {
        let page = api.project_history(project.id, start)?;
        activities.extend(page.activities);
        from = page.next;
    }
    activities.reverse();
    Ok(activities)
}

impl Explorer {
    pub fn new(api: Arc<dyn Api>, live: &Entity<Live>, cx: &mut Context<Self>) -> Self {
        // Holds at most one wake-up: enough, as everything is asked again.
        let (wake, woken) = async_channel::bounded(1);
        cx.subscribe(live, |this, _, _, _| this.refresh()).detach();

        let refresh = cx.spawn(async move |this, cx| {
            while let Ok((path, asked)) = this.update(cx, |this, cx| {
                let path = this.path.clone();
                let asked = ask(&this.api, cx, move |api| look(api, &path));
                (this.path.clone(), asked)
            }) {
                let answer = asked.await;
                let updated = this.update(cx, |this, cx| {
                    // Otherwise the human went elsewhere, which is already planned.
                    if this.path == path {
                        this.apply(answer);
                        cx.notify();
                    }
                });
                if updated.is_err() || woken.recv().await.is_err() {
                    break;
                }
            }
        });
        Self {
            api,
            path: String::new(),
            known: None,
            error: None,
            wake,
            _refresh: refresh,
        }
    }

    fn apply(&mut self, answer: Result<View, Error>) {
        match answer {
            Ok(view) => {
                self.known = Some(view);
                self.error = None;
            }
            // What is already known stays visible.
            Err(error) => self.error = Some(error),
        }
    }

    fn refresh(&self) {
        // Fails if this is already planned.
        let _ = self.wake.try_send(());
    }

    /// Shows another folder, once it is known.
    pub fn open(&mut self, path: String) {
        self.path = path;
        self.refresh();
    }

    /// The folder that is asked, which may not be known yet.
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn known(&self) -> Option<&View> {
        self.known.as_ref()
    }

    /// Why what is shown may be outdated.
    pub fn error(&self) -> Option<&Error> {
        self.error.as_ref()
    }
}
