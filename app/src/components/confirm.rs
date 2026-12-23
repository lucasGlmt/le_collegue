use std::rc::Rc;

use gpui::{App, InteractiveElement, ParentElement, SharedString, Styled, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{WindowExt, h_flex, v_flex};

use crate::i18n::tr;

/// Opens a dialog to confirm something that can't be undone. `action` says what
/// it is on the button that runs `on_confirm`.
pub fn confirm(
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    action: impl Into<SharedString>,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, text, action) = (title.into(), text.into(), action.into());
    let on_confirm = Rc::new(on_confirm);
    window.open_dialog(cx, move |dialog, _, _| {
        let on_confirm = Rc::clone(&on_confirm);
        dialog
            .title(title.clone())
            // Neither Enter nor a click elsewhere must be taken for an answer.
            .on_ok(|_, _, _| false)
            .overlay_closable(false)
            .child(
                v_flex().gap_4().child(text.clone()).child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(
                            Button::new("cancel")
                                .debug_selector(|| "cancel".into())
                                .label(tr!("cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("confirm")
                                .debug_selector(|| "confirm".into())
                                .danger()
                                .label(action.clone())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    on_confirm(window, cx);
                                }),
                        ),
                ),
            )
    });
}
