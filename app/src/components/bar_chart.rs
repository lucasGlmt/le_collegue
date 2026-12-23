use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    px, relative,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme, h_flex, v_flex};

/// A bar, and what is said about it when the mouse is over it.
pub struct Bar {
    pub value: u64,
    pub details: String,
}

/// Compares amounts over time. `highest` names the highest one, and `ends` the
/// first and last bars.
pub fn bar_chart(
    bars: Vec<Bar>,
    highest: String,
    ends: (String, String),
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let color = theme.ring;
    let hover = theme.list_hover;
    let max = bars.iter().map(|bar| bar.value).max().unwrap_or(0).max(1);
    let label = || div().text_xs().text_color(theme.muted_foreground);
    let bars = bars.into_iter().enumerate().map(|(index, bar)| {
        #[allow(clippy::cast_precision_loss)] // Only drawn.
        let share = bar.value as f32 / max as f32;
        let details = bar.details;
        // The whole column answers to the mouse, however small the bar is.
        v_flex()
            .id(("bar", index))
            .flex_1()
            .h_full()
            .justify_end()
            .px(px(1.0))
            .hover(move |style| style.bg(hover))
            .tooltip(move |window, cx| Tooltip::new(details.clone()).build(window, cx))
            .children((bar.value > 0).then(|| {
                div()
                    .w_full()
                    .min_h(px(2.0))
                    .h(relative(share))
                    .rounded_t(px(4.0))
                    .bg(color)
            }))
    });
    v_flex()
        .gap_1()
        .child(label().child(highest))
        .child(
            h_flex()
                .h(px(120.0))
                .w_full()
                .items_stretch()
                .border_t_1()
                .border_b_1()
                .border_color(theme.border)
                .children(bars),
        )
        .child(
            h_flex()
                .justify_between()
                .child(label().child(ends.0))
                .child(label().child(ends.1)),
        )
}

/// How much of a limit is used. It is full beyond it.
pub fn meter(value: u64, limit: u64, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let is_reached = value >= limit;
    #[allow(clippy::cast_precision_loss)] // Only drawn.
    let share = if is_reached {
        1.0
    } else {
        value as f32 / limit as f32
    };
    let color = if is_reached {
        theme.warning
    } else {
        theme.ring
    };
    div()
        .w_full()
        .h(px(6.0))
        .rounded_full()
        .bg(theme.muted)
        .child(div().h_full().w(relative(share)).rounded_full().bg(color))
}
