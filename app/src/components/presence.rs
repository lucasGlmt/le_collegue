use gpui::{App, IntoElement, Styled, div, px};
use gpui_component::ActiveTheme;
use protocol::{Mission, MissionStatus};

use crate::state::is_waiting;

/// A dot that says whether a colleague can work, or needs the human to.
pub fn presence(conversation: &Mission, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let color = if !conversation.running {
        theme.danger
    } else if is_waiting(conversation) {
        theme.warning
    } else if conversation.status == MissionStatus::Active {
        theme.success
    } else {
        theme.muted_foreground
    };
    div().flex_none().size(px(8.0)).rounded_full().bg(color)
}
