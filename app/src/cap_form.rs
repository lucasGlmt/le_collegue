use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::dialog::DialogId;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use uuid::Uuid;

use crate::components::toast;
use crate::labels;
use crate::state::Overview;

/// A dialog to limit what a colleague spends each month.
pub struct CapForm {
    overview: Entity<Overview>,
    colleague: Uuid,
    amount: Entity<InputState>,
    is_saving: bool,
    error: Option<String>,
    dialog: Option<DialogId>,
}

impl CapForm {
    pub fn open(
        overview: Entity<Overview>,
        (colleague, name): (Uuid, &str),
        cap: Option<u64>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = format!("Plafond de {name}");
        let form = cx.new(|cx| Self::new(overview, colleague, cap, window, cx));
        let content = form.clone();
        let dialog = window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(title.clone())
                .w(px(460.0))
                .overlay_closable(false)
                // The form closes it once saved.
                .on_ok(|_, _, _| false)
                .child(content.clone())
        });
        form.update(cx, |form, cx| {
            form.dialog = Some(dialog);
            form.amount
                .update(cx, |amount, cx| amount.focus(window, cx));
        });
    }

    fn new(
        overview: Entity<Overview>,
        colleague: Uuid,
        cap: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let amount = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Aucun plafond");
            if let Some(cap) = cap {
                state.set_value(labels::amount(cap), window, cx);
            }
            state
        });
        cx.subscribe_in(&amount, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.save(window, cx),
            InputEvent::Change => {
                this.error = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        Self {
            overview,
            colleague,
            amount,
            is_saving: false,
            error: None,
            dialog: None,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_saving {
            return;
        }
        let text = self.amount.read(cx).value().trim().to_owned();
        let cap = labels::parse_amount(&text);
        if cap.is_none() && !text.is_empty() {
            self.error = Some(labels::INVALID_AMOUNT.into());
            cx.notify();
            return;
        }
        self.is_saving = true;
        cx.notify();

        let colleague = self.colleague;
        let saved = self
            .overview
            .update(cx, |overview, cx| overview.set_cap(colleague, cap, cx));
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            // Fails if the dialog was closed: this is saved anyway.
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_saving = false;
                match saved {
                    Ok(()) => {
                        this.close(window, cx);
                        let done = match cap {
                            Some(_) => "Plafond enregistré.",
                            None => "Il n'y a plus de plafond.",
                        };
                        toast(done, window, cx);
                    }
                    Err(error) => this.error = Some(labels::error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.dialog.take() {
            window.close_dialog_by_id(dialog, cx);
        }
    }
}

impl Render for CapForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .gap_1()
                    .child("Dollars par mois")
                    .child(
                        div()
                            .debug_selector(|| "cap".into())
                            .child(Input::new(&self.amount).disabled(self.is_saving)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(labels::CAP_HELP),
                    ),
            )
            .children(
                self.error
                    .clone()
                    .map(|error| div().text_sm().text_color(theme.warning).child(error)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("cancel-cap")
                            .debug_selector(|| "cancel-cap".into())
                            .label("Annuler")
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    )
                    .child(
                        Button::new("save-cap")
                            .debug_selector(|| "save-cap".into())
                            .primary()
                            .label("Enregistrer")
                            .disabled(self.is_saving)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
