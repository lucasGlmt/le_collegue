//! What the screens show. Only this module calls the API, always in the
//! background so that the window never freezes.

mod missions;
mod open_mission;

use std::sync::Arc;
use std::time::Duration;

use client::{Api, Error};
use gpui::{App, AppContext, Task};

pub use missions::Missions;
pub use open_mission::OpenMission;

/// The API can't tell when something changes, so it is asked regularly.
const REFRESH: Duration = Duration::from_secs(3);

fn ask<T: Send + 'static>(
    api: &Arc<dyn Api>,
    cx: &App,
    question: impl FnOnce(&dyn Api) -> Result<T, Error> + Send + 'static,
) -> Task<Result<T, Error>> {
    let api = Arc::clone(api);
    cx.background_spawn(async move { question(&*api) })
}
