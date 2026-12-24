use std::collections::BTreeSet;

use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::dialog::DialogId;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use protocol::{Account, AccountDetails};
use uuid::Uuid;

use crate::components::toast;
use crate::i18n::tr;
use crate::labels;
use crate::state::{Missions, Overview};

/// A dialog to rename an account and choose the colleagues who can use it.
pub struct AccountForm {
    overview: Entity<Overview>,
    account: Account,
    name: Entity<InputState>,
    /// Those that can be chosen, with their names.
    colleagues: Vec<(Uuid, String)>,
    is_for_all: bool,
    chosen: BTreeSet<Uuid>,
    is_saving: bool,
    error: Option<String>,
    dialog: Option<DialogId>,
}

impl AccountForm {
    pub fn open(
        overview: Entity<Overview>,
        missions: &Entity<Missions>,
        plugin: &str,
        account: Account,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = labels::account(plugin, &account.name);
        let colleagues = missions.read(cx).colleagues().iter();
        let colleagues = colleagues.map(|c| (c.id, c.name.clone())).collect();
        let form = cx.new(|cx| Self::new(overview, account, colleagues, window, cx));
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
        form.update(cx, |form, _| form.dialog = Some(dialog));
    }

    fn new(
        overview: Entity<Overview>,
        account: Account,
        colleagues: Vec<(Uuid, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(account.name.clone()));
        cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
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
            is_for_all: account.colleagues.is_none(),
            chosen: account.colleagues.iter().flatten().copied().collect(),
            account,
            name,
            colleagues,
            is_saving: false,
            error: None,
            dialog: None,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_saving {
            return;
        }
        let details = AccountDetails {
            name: self.name.read(cx).value().trim().to_owned(),
            colleagues: (!self.is_for_all).then(|| self.chosen.iter().copied().collect()),
        };
        let id = self.account.id.clone();
        let saved = self
            .overview
            .update(cx, |overview, cx| overview.change_account(id, details, cx));
        self.is_saving = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            // Fails if the dialog was closed: this is saved anyway.
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_saving = false;
                match saved {
                    Ok(()) => {
                        this.close(window, cx);
                        toast(tr!("account-saved"), window, cx);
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

    fn all(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let all = Checkbox::new("for-all")
            .label(tr!("account-for-all"))
            .checked(self.is_for_all)
            .on_change(cx.listener(|this, checked, _, cx| {
                this.is_for_all = *checked;
                // From there, one is easily removed.
                if !this.is_for_all && this.chosen.is_empty() {
                    this.chosen = this.colleagues.iter().map(|(id, _)| *id).collect();
                }
                cx.notify();
            }));
        h_flex().child(div().debug_selector(|| "for-all".into()).child(all))
    }

    fn colleague(
        &self,
        index: usize,
        id: Uuid,
        name: &str,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let colleague = Checkbox::new(("for-colleague", index))
            .label(name.to_owned())
            .checked(self.chosen.contains(&id))
            .on_change(cx.listener(move |this, checked, _, cx| {
                match checked {
                    true => this.chosen.insert(id),
                    false => this.chosen.remove(&id),
                };
                cx.notify();
            }));
        h_flex().child(
            div()
                .debug_selector(move || format!("for-colleague-{index}"))
                .child(colleague),
        )
    }
}

impl Render for AccountForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colleagues = (!self.is_for_all).then(|| {
            let colleagues = self.colleagues.iter().enumerate();
            v_flex().pl_6().gap_2().children(
                colleagues.map(|(index, (id, name))| self.colleague(index, *id, name, cx)),
            )
        });
        v_flex()
            .gap_4()
            .child(
                v_flex().gap_1().child(tr!("account-name")).child(
                    div()
                        .debug_selector(|| "account-name".into())
                        .child(Input::new(&self.name).disabled(self.is_saving)),
                ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(tr!("account-access"))
                    .child(self.all(cx))
                    .children(colleagues),
            )
            .children(
                self.error
                    .clone()
                    .map(|error| div().text_sm().text_color(cx.theme().warning).child(error)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("cancel-account")
                            .debug_selector(|| "cancel-account".into())
                            .label(tr!("cancel"))
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    )
                    .child(
                        Button::new("save-account")
                            .debug_selector(|| "save-account".into())
                            .primary()
                            .label(tr!("save"))
                            .disabled(self.is_saving)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
