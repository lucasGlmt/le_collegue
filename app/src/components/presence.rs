use gpui::prelude::FluentBuilder;
use gpui::{App, InteractiveElement, IntoElement, ParentElement, Styled, div, px};
use gpui_component::{ActiveTheme, Icon};
use protocol::{Mission, MissionStatus};

use crate::state::is_waiting;

/// A dot that says whether a colleague can work, is busy with a sprint, or needs the
/// human to go on. A palm tree if it is on leave.
pub fn presence(conversation: &Mission, is_busy: bool, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let dot = div().flex_none().size(px(8.0)).rounded_full();
    if !conversation.running {
        // Hollow, not to look busy.
        return dot.border_2().border_color(theme.danger);
    }
    if is_waiting(conversation) {
        return dot.bg(theme.warning);
    }
    if conversation.away {
        // As wide with its margins as the others.
        return div()
            .debug_selector(|| "away".into())
            .flex_none()
            .size(px(14.0))
            .mx(px(-3.0))
            .child(
                Icon::default()
                    .path("icons/tree-palm.svg")
                    .size(px(14.0))
                    .text_color(theme.muted_foreground),
            );
    }
    if conversation.status != MissionStatus::Active {
        return dot.bg(theme.muted_foreground);
    }
    dot.when_else(
        is_busy,
        |dot| {
            // As wide with its margins as the others.
            dot.debug_selector(|| "busy".into())
                .size(px(12.0))
                .mx(px(-2.0))
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.danger)
                .child(div().w(px(6.0)).h(px(2.0)).rounded_full().bg(gpui::white()))
        },
        |dot| dot.bg(theme.success),
    )
}
