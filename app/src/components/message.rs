use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, div, px, relative,
};
use gpui_component::{ActiveTheme, h_flex, v_flex};
use jiff::Timestamp;

use super::{Author, avatar, avatar_size, rich_text};
use crate::i18n::tr;
use crate::{labels, theme as colors};

/// What to show of a message.
pub struct Message<'a> {
    /// Unique in the screen.
    pub id: ElementId,
    /// `None` for the human, whose messages are on the right.
    pub author: Option<Author>,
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

pub fn message(message: Message, cx: &App) -> AnyElement {
    let is_human = message.author.is_none();
    let content = match message.content {
        Content::Text(text) => rich_text(message.id.clone(), text, is_human, cx).into_any_element(),
        Content::Element(element) => element,
    };
    let group = SharedString::from(message.id.to_string());
    let hour = hour(message.at, message.is_next, &group, cx);
    let row = h_flex().group(group).w_full().line_height(relative(1.55));
    match message.author {
        None => {
            let bubble = v_flex()
                .min_w_0()
                .max_w(relative(0.78))
                .px_4()
                .py(px(10.0))
                .rounded(px(20.0))
                // Points to the human.
                .rounded_br(px(6.0))
                .overflow_hidden()
                .bg(colors::human_message(cx))
                .when(message.at.is_none(), |bubble| bubble.opacity(0.6))
                .child(content)
                .children(message.footer);
            row.justify_end()
                .items_end()
                .gap_2()
                .child(hour.pb_2())
                .child(bubble)
        }
        Some(author) => {
            let (side, title) = match message.is_next {
                true => (hour.pt(px(3.0)).into_any_element(), None),
                false => {
                    let title = h_flex()
                        .gap_2()
                        .items_baseline()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(author.name.clone()),
                        )
                        .child(hour);
                    let avatar = avatar(&author, avatar_size(), cx).into_any_element();
                    (avatar, Some(title))
                }
            };
            // Without any frame: the text is on the page.
            row.items_start()
                .gap_3()
                .child(
                    h_flex()
                        .flex_none()
                        .w(avatar_size())
                        .justify_center()
                        .child(side),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .children(title)
                        .child(div().max_w_full().child(content))
                        .children(message.footer),
                )
        }
    }
    .into_any_element()
}

/// When it was written, only under the mouse if the previous message tells it.
fn hour(at: Option<Timestamp>, is_next: bool, group: &SharedString, cx: &App) -> gpui::Div {
    let hour = div()
        .flex_none()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(at.map_or_else(|| tr!("sending"), labels::hour));
    match at.is_some() && is_next {
        true => hour
            .opacity(0.0)
            .group_hover(group.clone(), |hour| hour.opacity(1.0)),
        false => hour,
    }
}
