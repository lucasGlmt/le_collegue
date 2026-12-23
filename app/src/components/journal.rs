use gpui::{App, IntoElement, ParentElement, Styled, div};
use gpui_component::{ActiveTheme, h_flex, v_flex};
use protocol::Entry;

use super::raw_text;
use crate::labels;

/// What happened during a mission.
pub fn journal(entries: &[Entry], cx: &App) -> impl IntoElement + use<> {
    let entries: Vec<_> = entries.iter().map(|item| entry(item, cx)).collect();
    v_flex().gap_4().children(entries)
}

fn entry(entry: &Entry, cx: &App) -> impl IntoElement + use<> {
    let (title, details) = labels::event(&entry.event);
    let details = details.into_iter().filter(|text| !text.is_empty());

    v_flex()
        .gap_2()
        .child(
            h_flex().justify_between().gap_4().child(title).child(
                div()
                    .flex_none()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(labels::time(entry.at)),
            ),
        )
        .children(
            details
                .map(|text| raw_text(text.to_owned().into(), cx))
                .collect::<Vec<_>>(),
        )
}
