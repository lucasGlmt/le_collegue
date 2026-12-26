use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::dialog::DialogId;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use protocol::Budget;

use crate::components::toast;
use crate::i18n::tr;
use crate::labels;
use crate::state::Overview;

/// A dialog to limit what all colleagues spend together each month.
pub struct BudgetForm {
    overview: Entity<Overview>,
    amount: Entity<InputState>,
    /// A percentage of it.
    alert: Entity<InputState>,
    is_saving: bool,
    error: Option<String>,
    dialog: Option<DialogId>,
}

impl BudgetForm {
    pub fn open(overview: Entity<Overview>, budget: Budget, window: &mut Window, cx: &mut App) {
        let title = tr!("budget-title");
        let form = cx.new(|cx| Self::new(overview, budget, window, cx));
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
        budget: Budget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = |placeholder: String, value: Option<String>| {
            let input = cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder(placeholder);
                if let Some(value) = value {
                    state.set_value(value, window, cx);
                }
                state
            });
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.save(window, cx),
                InputEvent::Change => {
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            })
            .detach();
            input
        };
        let amount = input(tr!("budget-none"), budget.monthly.map(labels::amount));
        let alert = budget.alert.map(|alert| alert.to_string());
        let alert = input(tr!("budget-alert-none"), alert);
        Self {
            overview,
            amount,
            alert,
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
        let monthly = labels::parse_amount(&text);
        if monthly.is_none() && !text.is_empty() {
            self.error = Some(tr!("cap-invalid"));
            cx.notify();
            return;
        }
        let text = self.alert.read(cx).value();
        let text = text.trim_matches(['%', ' ', '\u{a0}']);
        let alert = text.parse().ok().filter(|alert| (1..=99).contains(alert));
        if alert.is_none() && !text.is_empty() {
            self.error = Some(tr!("budget-alert-invalid"));
            cx.notify();
            return;
        }
        let budget = Budget { monthly, alert };
        self.is_saving = true;
        cx.notify();

        let saved = self
            .overview
            .update(cx, |overview, cx| overview.set_budget(budget, cx));
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            // Fails if the dialog was closed: this is saved anyway.
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_saving = false;
                match saved {
                    Ok(()) => {
                        this.close(window, cx);
                        let done = match monthly {
                            Some(_) => tr!("budget-saved"),
                            None => tr!("budget-removed"),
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

impl Render for BudgetForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let help = |text: String| {
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .gap_1()
                    .child(tr!("cap-label"))
                    .child(
                        div()
                            .debug_selector(|| "budget-amount".into())
                            .child(Input::new(&self.amount).disabled(self.is_saving)),
                    )
                    .child(help(tr!("budget-help"))),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(tr!("budget-alert-label"))
                    .child(
                        div()
                            .debug_selector(|| "budget-alert".into())
                            .child(Input::new(&self.alert).disabled(self.is_saving)),
                    )
                    .child(help(tr!("budget-alert-help"))),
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
                        Button::new("cancel-budget")
                            .debug_selector(|| "cancel-budget".into())
                            .label(tr!("cancel"))
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    )
                    .child(
                        Button::new("save-budget")
                            .debug_selector(|| "save-budget".into())
                            .primary()
                            .label(tr!("save"))
                            .disabled(self.is_saving)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
