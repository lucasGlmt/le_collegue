//! What the screens show. Only this module calls the API, always in the
//! background so that the window never freezes.

mod administration;
mod changes;
mod connection;
mod explorer;
mod files;
mod live;
mod missions;
mod news;
mod open_mission;
mod preview;
mod projects;
pub mod releases;
mod thread;

use std::sync::Arc;

use client::{Api, Error};
use gpui::{App, AppContext, Task};
use protocol::{Action, Mission, MissionStatus, State};
use uuid::Uuid;

pub use administration::Overview;
pub use changes::{
    Attached, FileChange, Sent, attach, change, image_extension, is_editable, join, name_of,
    read_text, send,
};
pub use connection::{Connect, Credentials, connect, forget, load, save};
pub use explorer::{Explorer, View};
#[cfg(test)]
pub use files::downloads;
pub use files::{FileError, download};
pub use live::Live;
pub use missions::Missions;
pub use news::{News, Seen, find, last_message};
pub use open_mission::{Change, Changed, OpenMission, pending_request};
pub use preview::{Preview, PreviewError, Sheet, is_previewable, preview};
pub use projects::Projects;
pub use thread::{Line, Notice, Place, Thread, Unsent, is_waiting};

/// Emitted once an API accepts the credentials typed by the human.
pub struct Connected {
    pub api: Arc<dyn Api>,
    pub credentials: Credentials,
}

/// Whether nothing can change a mission anymore.
pub fn is_over(mission: &Mission) -> bool {
    matches!(
        mission.status,
        MissionStatus::Completed | MissionStatus::Cancelled
    )
}

/// Whether the agent is thinking or acting.
pub fn is_working(mission: &Mission) -> bool {
    mission.running && !mission.away && mission.state == State::Ready
}

pub fn ask<T: Send + 'static>(
    api: &Arc<dyn Api>,
    cx: &App,
    question: impl FnOnce(&dyn Api) -> Result<T, Error> + Send + 'static,
) -> Task<Result<T, Error>> {
    let api = Arc::clone(api);
    cx.background_spawn(async move { question(&*api) })
}

/// Lets all agents read a site, then approves the request about one of its pages.
fn trust(api: &dyn Api, mission: Uuid, site: &str, request: usize) -> Result<Mission, Error> {
    api.trust_site(site)?;
    api.act(mission, &Action::Approve { request })
}
