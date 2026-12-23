use gpui::{IntoElement, ParentElement};
use gpui_component::tag::Tag;
use protocol::MissionStatus;

use crate::labels;

pub fn status_tag(status: MissionStatus) -> impl IntoElement {
    let tag = match status {
        MissionStatus::Active => Tag::success(),
        MissionStatus::Paused => Tag::warning(),
        MissionStatus::Pending => Tag::info(),
        MissionStatus::Draft | MissionStatus::Completed | MissionStatus::Cancelled => {
            Tag::secondary()
        }
    };
    // Filled tags are hard to read with the dark theme.
    tag.outline().child(labels::status(status))
}
