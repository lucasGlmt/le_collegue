use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    px,
};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName;
use jiff::Timestamp;
use protocol::Promise;

use crate::labels;

/// What a colleague has yet to do for the human, the most urgent first. Nothing if there is
/// none.
pub fn promises(promises: &[Promise], cx: &App) -> Option<impl IntoElement + use<>> {
    if promises.is_empty() {
        return None;
    }
    let theme = cx.theme();
    let now = Timestamp::now();
    let mut promises: Vec<_> = promises.iter().collect();
    promises.sort_by_key(|promise| promise.due);
    let lines = promises.into_iter().enumerate().map(|(index, promise)| {
        let (icon, color) = match promise.due <= now {
            true => (IconName::CircleAlert, theme.warning),
            false => (IconName::Clock, theme.muted_foreground),
        };
        h_flex()
            .debug_selector(move || format!("promise-{index}"))
            .gap_2()
            .child(Icon::new(icon).xsmall().text_color(color))
            .child(div().min_w_0().truncate().child(promise.title.clone()))
            .child(
                div()
                    .flex_none()
                    .text_color(color)
                    .child(labels::due(promise.due, now)),
            )
    });
    Some(
        v_flex()
            .id("promises")
            .flex_none()
            // There may be many.
            .max_h(px(88.0))
            .overflow_y_scroll()
            .px_2()
            .gap_1()
            .text_xs()
            .children(lines),
    )
}
