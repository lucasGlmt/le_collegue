use std::cell::Cell;

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::dialog::DialogId;
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use protocol::{Colleague, MAX_INSTRUCTIONS};

use crate::components::toast;
use crate::i18n::tr;
use crate::labels;
use crate::state::Missions;

/// A dialog to add a colleague, or to change the instructions of one.
pub struct ColleagueForm {
    missions: Entity<Missions>,
    /// The one to change, or `None` to add one.
    colleague: Option<Colleague>,
    name: Entity<InputState>,
    instructions: Entity<TextareaState>,
    is_saving: bool,
    error: Option<String>,
    dialog: Option<DialogId>,
}

/// Emitted once a colleague is added.
pub struct Created(pub Colleague);

impl EventEmitter<Created> for ColleagueForm {}

impl ColleagueForm {
    /// Opens the dialog, to change `colleague` or to add one if it is `None`.
    pub fn open(
        missions: Entity<Missions>,
        colleague: Option<Colleague>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let title = match &colleague {
            Some(colleague) => tr!("configure-colleague", name = colleague.name.as_str()),
            None => tr!("new-colleague"),
        };
        let is_new = colleague.is_none();
        let form = cx.new(|cx| Self::new(missions, colleague, window, cx));

        let content = form.clone();
        // The content may be drawn again: this must not move the cursor.
        let is_first = Cell::new(true);
        let dialog = window.open_dialog(cx, move |dialog, window, cx| {
            if is_first.replace(false) {
                content.update(cx, |form, cx| {
                    if is_new {
                        form.name.update(cx, |name, cx| name.focus(window, cx));
                    } else {
                        let instructions = &form.instructions;
                        instructions.update(cx, |text, cx| text.focus(window, cx));
                    }
                });
            }
            dialog
                .title(title.clone())
                .w(px(560.0))
                // What is written would be lost by a click elsewhere.
                .overlay_closable(false)
                // The form closes it once saved.
                .on_ok(|_, _, _| false)
                .child(content.clone())
        });
        form.update(cx, |form, _| form.dialog = Some(dialog));
        form
    }

    fn new(
        missions: Entity<Missions>,
        colleague: Option<Colleague>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr!("colleague-name-example")));
        cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.save(window, cx),
            InputEvent::Change => this.edited(cx),
            _ => {}
        })
        .detach();

        let text = colleague
            .as_ref()
            .map(|colleague| colleague.instructions.clone())
            .unwrap_or_default();
        let instructions = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .auto_grow(6, 14)
                .placeholder(tr!("instructions-example"));
            state.set_value(text, window, cx);
            state
        });
        cx.subscribe(&instructions, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.edited(cx);
            }
        })
        .detach();

        Self {
            missions,
            colleague,
            name,
            instructions,
            is_saving: false,
            error: None,
            dialog: None,
        }
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        let instructions = self.instructions.read(cx).value().trim().to_owned();
        if self.is_saving || (self.colleague.is_none() && name.is_empty()) {
            return;
        }
        let length = instructions.chars().count();
        if length > MAX_INSTRUCTIONS {
            self.error = Some(tr!(
                "instructions-too-long",
                length = length,
                max = MAX_INSTRUCTIONS
            ));
        } else if self.colleague.is_none() && self.missions.read(cx).is_name_taken(&name) {
            // `@Name` would mean both.
            self.error = Some(tr!("name-taken", name = name.as_str()));
        }
        cx.notify();
        if self.error.is_some() {
            return;
        }

        self.is_saving = true;
        let is_new = self.colleague.is_none();
        let id = self.colleague.as_ref().map(|colleague| colleague.id);
        let saved = self.missions.update(cx, |missions, cx| match id {
            Some(id) => missions.instruct(id, instructions, cx),
            None => missions.create_colleague(name, instructions, cx),
        });
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            // Fails if the dialog was closed: this is saved anyway.
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_saving = false;
                match saved {
                    Ok(colleague) => {
                        this.close(window, cx);
                        let text = match is_new {
                            true => tr!("colleague-created", name = colleague.name.as_str()),
                            false => tr!("instructions-saved"),
                        };
                        toast(text, window, cx);
                        if is_new {
                            cx.emit(Created(colleague));
                        }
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

impl Render for ColleagueForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let name = self.colleague.is_none().then(|| {
            v_flex()
                .gap_1()
                .child(tr!("colleague-name"))
                .child(Input::new(&self.name).disabled(self.is_saving))
        });
        let is_incomplete =
            self.colleague.is_none() && self.name.read(cx).value().trim().is_empty();
        let save = match (&self.colleague, self.is_saving) {
            (_, true) => tr!("saving"),
            (Some(_), false) => tr!("save"),
            (None, false) => tr!("colleague-create"),
        };

        v_flex()
            .gap_4()
            .children(name)
            .child(
                v_flex()
                    .gap_1()
                    .child(tr!("instructions"))
                    .child(
                        div()
                            .debug_selector(|| "instructions".into())
                            .child(Textarea::new(&self.instructions).disabled(self.is_saving)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(tr!("instructions-help")),
                    ),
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
                        Button::new("cancel-colleague")
                            .debug_selector(|| "cancel-colleague".into())
                            .label(tr!("cancel"))
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    )
                    .child(
                        Button::new("save-colleague")
                            .debug_selector(|| "save-colleague".into())
                            .primary()
                            .label(save)
                            .disabled(self.is_saving || is_incomplete)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
