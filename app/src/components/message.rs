use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ElementId, FontWeight, IntoElement, ParentElement, SharedString, Styled, div,
    px, relative,
};
use gpui_component::{ActiveTheme, h_flex, v_flex};
use jiff::Timestamp;

use super::rich_text;
use crate::i18n::tr;
use crate::{labels, theme as colors};

/// What to show of a message.
pub struct Message<'a> {
    /// Unique in the screen.
    pub id: ElementId,
    /// `None` for the human, whose messages are on the right.
    pub author: Option<SharedString>,
    /// `None` while it is being sent.
    pub at: Option<Timestamp>,
    pub content: Content<'a>,
    /// Whether it follows another one of the same author, who is not named again.
    pub is_next: bool,
    /// Under the text.
    pub footer: Option<AnyElement>,
}

/// What a message holds.
pub enum Content<'a> {
    /// Markdown.
    Text(&'a str),
    Element(AnyElement),
}

pub fn message(message: Message, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let is_human = message.author.is_none();
    let header = (!message.is_next).then(|| {
        h_flex()
            .gap_2()
            .px_1()
            .text_xs()
            .text_color(theme.muted_foreground)
            .children(message.author.map(|author| {
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(author)
            }))
            .child(message.at.map_or_else(|| tr!("sending"), labels::hour))
    });

    let bubble = v_flex()
        .max_w_full()
        .overflow_hidden()
        .rounded(px(10.0))
        .border_1()
        .map(|bubble| match is_human {
            true => bubble
                .bg(theme.primary)
                .border_color(theme.primary)
                .text_color(theme.primary_foreground),
            false => bubble
                .bg(colors::colleague_message(cx))
                .border_color(theme.border),
        })
        .when(message.at.is_none(), |bubble| bubble.opacity(0.6))
        .child(
            div()
                .px_3()
                .py_2()
                .line_height(relative(1.5))
                .child(match message.content {
                    Content::Text(text) => {
                        rich_text(message.id, text, is_human, cx).into_any_element()
                    }
                    Content::Element(element) => element,
                }),
        )
        .children(message.footer);

    let column = v_flex()
        .max_w(relative(0.78))
        .gap_1()
        .children(header)
        .child(bubble);
    let row = h_flex().w_full();
    match is_human {
        true => row.justify_end().child(column.items_end()),
        false => row.child(column.items_start()),
    }
}
