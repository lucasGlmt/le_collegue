//! What the screens show. Only this module calls the API, always in the
//! background so that the window never freezes.

mod administration;
mod connection;
mod live;
mod missions;
mod open_mission;
mod thread;

use std::sync::Arc;

use client::{Api, Error};
use gpui::{App, AppContext, Task};
use protocol::{Mission, MissionStatus};

pub use administration::Overview;
pub use connection::{Connect, Credentials, connect, forget, load, save};
pub use live::Live;
pub use missions::Missions;
pub use open_mission::{Change, Changed, OpenMission};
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

fn ask<T: Send + 'static>(
    api: &Arc<dyn Api>,
    cx: &App,
    question: impl FnOnce(&dyn Api) -> Result<T, Error> + Send + 'static,
) -> Task<Result<T, Error>> {
    let api = Arc::clone(api);
    cx.background_spawn(async move { question(&*api) })
}
