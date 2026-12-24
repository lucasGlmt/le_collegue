use gpui::{App, IntoElement, ParentElement, SharedString, Styled, div};
use gpui_component::ActiveTheme;

use crate::theme as colors;

/// Text of an agent, shown as is: nothing in it is interpreted.
pub fn raw_text(text: SharedString, cx: &App) -> impl IntoElement + use<> {
    div()
        .w_full()
        .p_2()
        .rounded_md()
        .bg(colors::code(cx))
        .font_family(cx.theme().mono_font_family.clone())
        .text_sm()
        .child(text)
}
