use gpui::{AnyElement, App, IntoElement, ParentElement, Pixels, Styled, px};
use gpui_component::{ActiveTheme, TitleBar, h_flex};

/// Of the bar at the top of the window, whose parts must be aligned.
pub const TOP_BAR_HEIGHT: Pixels = px(56.0);

/// The top of a screen. The window has no other title bar: it is moved from here.
pub fn top_bar(content: AnyElement, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    TitleBar::new()
        .h(TOP_BAR_HEIGHT)
        .pl_6()
        .bg(theme.background)
        .border_color(theme.border)
        .child(h_flex().flex_1().min_w_0().pr_4().child(content))
}
