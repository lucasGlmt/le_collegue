use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::dialog::DialogId;
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use gpui_component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};

use crate::components::toast;
use crate::i18n::tr;
use crate::labels;
use crate::state::Overview;

/// A dialog to choose the commands that nobody can run on computers.
pub struct BlockedForm {
    overview: Entity<Overview>,
    /// One per line.
    commands: Entity<TextareaState>,
    is_saving: bool,
    error: Option<String>,
    dialog: Option<DialogId>,
}

impl BlockedForm {
    pub fn open(overview: Entity<Overview>, blocked: &[String], window: &mut Window, cx: &mut App) {
        let title = tr!("blocked-title");
        let form = cx.new(|cx| Self::new(overview, blocked, window, cx));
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
            form.commands
                .update(cx, |commands, cx| commands.focus(window, cx));
        });
    }

    fn new(
        overview: Entity<Overview>,
        blocked: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let commands = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(8, 16);
            state.set_value(blocked.join("\n"), window, cx);
            state
        });
        cx.subscribe(&commands, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.error = None;
                cx.notify();
            }
        })
        .detach();
        Self {
            overview,
            commands,
            is_saving: false,
            error: None,
            dialog: None,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_saving {
            return;
        }
        let text = self.commands.read(cx).value();
        let commands: Vec<_> = text.lines().map(str::to_owned).collect();
        self.is_saving = true;
        cx.notify();

        let saved = self
            .overview
            .update(cx, |overview, cx| overview.block_commands(commands, cx));
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            // Fails if the dialog was closed: this is saved anyway.
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_saving = false;
                match saved {
                    Ok(()) => {
                        this.close(window, cx);
                        toast(tr!("blocked-saved"), window, cx);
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

impl Render for BlockedForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .debug_selector(|| "blocked".into())
                            .child(Textarea::new(&self.commands).disabled(self.is_saving)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(tr!("blocked-help")),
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
                        Button::new("cancel-blocked")
                            .debug_selector(|| "cancel-blocked".into())
                            .label(tr!("cancel"))
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    )
                    .child(
                        Button::new("save-blocked")
                            .debug_selector(|| "save-blocked".into())
                            .primary()
                            .label(tr!("save"))
                            .disabled(self.is_saving)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
