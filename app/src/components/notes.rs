use gpui::{App, IntoElement, ParentElement, Styled, div};
use gpui_component::{ActiveTheme, v_flex};
use protocol::Note;

use super::raw_text;
use crate::labels;

/// What the agent keeps in mind.
pub fn notes(notes: &[Note], cx: &App) -> impl IntoElement + use<> {
    let notes: Vec<_> = notes
        .iter()
        .map(|note| {
            v_flex()
                .gap_2()
                .child(note.title.clone())
                .child(raw_text(note.text.clone().into(), cx))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("Écrite par {}", labels::author(note.author))),
                )
        })
        .collect();
    v_flex().gap_4().children(notes)
}
