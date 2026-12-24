//! The language of the app, and how the server is set up.

use gpui::{Context, Div, InteractiveElement, IntoElement, ParentElement, Styled, div};
use gpui_component::button::Button;
use gpui_component::{ActiveTheme, Selectable, Sizable, h_flex, v_flex};
use protocol::Administration;

use super::{AdministrationScreen, title};
use crate::app_view::LanguageChanged;
use crate::components::toast_warning;
use crate::i18n::{self, Language, tr};
use crate::labels;
use crate::theme::scaled;

impl AdministrationScreen {
    pub(super) fn settings(known: &Administration, cx: &Context<Self>) -> Div {
        v_flex()
            .gap_8()
            .child(Self::language(cx))
            .child(Self::setup(known, cx))
    }

    fn language(cx: &Context<Self>) -> impl IntoElement + use<> {
        let choices = [None].into_iter().chain(Language::ALL.map(Some));
        let buttons = choices.map(|choice| {
            let code = choice.map_or("system", Language::code);
            Button::new(code)
                .debug_selector(move || format!("language-{code}"))
                .small()
                .label(choice.map_or_else(|| tr!("language-system"), |l| l.name().into()))
                .selected(i18n::choice() == choice)
                .on_click(cx.listener(move |_, _, window, cx| {
                    let is_kept = i18n::choose(choice).is_ok();
                    cx.emit(LanguageChanged);
                    if !is_kept {
                        toast_warning(tr!("language-unsaved"), window, cx);
                    }
                }))
        });
        v_flex()
            .gap_2()
            .child(title(tr!("language")))
            .child(h_flex().flex_wrap().gap_2().children(buttons))
    }

    fn setup(known: &Administration, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let lines = labels::setup(known).map(|(name, value)| {
            h_flex()
                .items_start()
                .gap_4()
                .child(
                    div()
                        .w(scaled(180.0))
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .child(name),
                )
                .child(div().flex_1().min_w_0().child(value))
        });
        v_flex()
            .gap_2()
            .child(title(tr!("server")))
            .children(lines)
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(tr!("setup-help")),
            )
    }
}
