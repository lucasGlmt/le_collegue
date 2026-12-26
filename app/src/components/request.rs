use gpui::{App, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px};
use gpui_component::{ActiveTheme, h_flex, v_flex};
use protocol::Field;

use super::raw_text;
use crate::i18n::tr;
use crate::labels;

/// What a colleague asks to approve. The names of the parts are ours, next to the raw text: it
/// can't look like one of them.
pub fn request_fields(fields: Vec<Field>, cx: &App) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let font = cx.theme().mono_font_family.clone();
    let fields: Vec<_> = fields
        .into_iter()
        .map(|field| {
            if field.name.is_empty() {
                return raw_text(field.value.into(), cx).into_any_element();
            }
            let name = div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted)
                .child(labels::field(field.name));
            if field.value.trim().is_empty() {
                let empty = div().text_sm().italic().text_color(muted);
                let empty = empty.child(tr!("approval-field-empty"));
                return h_flex().gap_3().child(name).child(empty).into_any_element();
            }
            let value = SharedString::from(labels::value(&field));
            if field.is_content {
                let text = raw_text(value, cx);
                return v_flex().gap_1().child(name).child(text).into_any_element();
            }
            let value = div()
                .flex_1()
                .min_w_0()
                .font_family(font.clone())
                .text_sm()
                .child(value);
            h_flex()
                .items_start()
                .gap_3()
                .child(name.flex_none().w(px(150.0)))
                .child(value)
                .into_any_element()
        })
        .collect();
    v_flex().w_full().gap_2().children(fields)
}
