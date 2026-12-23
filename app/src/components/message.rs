use gpui::{App, ElementId, IntoElement, ParentElement, SharedString, Styled, div, px, relative};
use gpui_component::{ActiveTheme, h_flex, v_flex};
use jiff::Timestamp;

use super::rich_text;
use crate::{labels, theme as colors};

/// A message: those of the human are on the right, without `author`. It has no
/// time while it is being sent.
///
/// `id` must be unique in the screen.
pub fn message(
    id: ElementId,
    author: Option<SharedString>,
    at: Option<Timestamp>,
    text: &str,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let is_human = author.is_none();
    let time = at.map_or("Envoi…".into(), labels::short_time);
    let header = author.map_or(time.clone(), |author| format!("{author} · {time}"));

    let bubble = v_flex()
        .max_w(relative(0.75))
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(header),
        )
        .child(
            div()
                .px_3()
                .py_2()
                .rounded(px(10.0))
                .bg(if is_human {
                    colors::human_message()
                } else {
                    theme.muted
                })
                .child(rich_text(id, text, cx)),
        );
    let row = h_flex().w_full();
    if is_human {
        row.justify_end().child(bubble.items_end())
    } else {
        row.child(bubble.items_start())
    }
}
