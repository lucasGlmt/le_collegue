use std::sync::Arc;

use client::Api;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::{ActiveTheme, Disableable, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName;
use protocol::{Action, MAX_NOTE_TEXT, MAX_NOTE_TITLE, MAX_NOTES, Note};
use uuid::Uuid;

use crate::components::{confirm, error_alert, toast};
use crate::i18n::tr;
use crate::state::{Change, Changed, Live, OpenMission};
use crate::{labels, theme as colors};

/// A dialog with what a colleague knows, whatever its missions: the notes of its
/// conversation. The human can add, correct and delete them.
pub struct MemoryDialog {
    conversation: Entity<OpenMission>,
    name: String,
    /// The note being written, if any.
    editing: Option<Editing>,
    title: Entity<InputState>,
    text: Entity<TextareaState>,
    error: Option<String>,
}

/// Which note is written.
#[derive(Clone, Copy, PartialEq)]
enum Editing {
    New,
    /// Its title is known, and can't be changed.
    Existing,
}

impl MemoryDialog {
    /// Opens the dialog, for the colleague of this name.
    pub fn open(
        api: Arc<dyn Api>,
        live: &Entity<Live>,
        conversation: Uuid,
        name: String,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = tr!("memory-title", name = name.as_str());
        let conversation = cx.new(|cx| OpenMission::new(api, live, conversation, cx));
        let content = cx.new(|cx| Self::new(conversation, name, window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(title.clone())
                .w(px(600.0))
                // What is written would be lost by a click elsewhere, or by Enter.
                .overlay_closable(false)
                .on_ok(|_, _, _| false)
                .child(content.clone())
        });
    }

    fn new(
        conversation: Entity<OpenMission>,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&conversation, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&conversation, window, |this, _, changed, window, cx| {
            this.changed(changed, window, cx);
        })
        .detach();
        let title = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("note-title-example")));
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 10)
                .placeholder(tr!("note-text-example"))
        });
        cx.subscribe(&title, |this, _, event, cx| this.edited(event, cx))
            .detach();
        cx.subscribe(&text, |this, _, event, cx| this.edited(event, cx))
            .detach();
        Self {
            conversation,
            name,
            editing: None,
            title,
            text,
            error: None,
        }
    }

    fn edited(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        if matches!(event, InputEvent::Change) {
            self.error = None;
            cx.notify();
        }
    }

    fn changed(&mut self, changed: &Changed, window: &mut Window, cx: &mut Context<Self>) {
        match (&changed.result, &changed.change) {
            (Err(error), _) => self.error = Some(labels::error(error)),
            (Ok(()), Change::Act(actions)) => {
                self.editing = None;
                let text = match actions.last() {
                    Some(Action::DeleteNote { .. }) => tr!("note-deleted"),
                    _ => tr!("note-saved"),
                };
                toast(text, window, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn notes<'a>(&self, cx: &'a App) -> &'a [Note] {
        let details = self.conversation.read(cx).details();
        details.map_or(&[], |details| &details.notes)
    }

    fn edit(&mut self, note: Option<Note>, window: &mut Window, cx: &mut Context<Self>) {
        let is_new = note.is_none();
        let (title, text) = note.map(|note| (note.title, note.text)).unwrap_or_default();
        self.title.update(cx, |input, cx| {
            input.set_value(title, window, cx);
            if is_new {
                input.focus(window, cx);
            }
        });
        self.text.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            if !is_new {
                input.focus(window, cx);
            }
        });
        self.error = None;
        self.editing = Some(match is_new {
            true => Editing::New,
            false => Editing::Existing,
        });
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let title = self.title.read(cx).value().trim().to_owned();
        let text = self.text.read(cx).value().trim().to_owned();
        let is_known = self.notes(cx).iter().any(|note| note.title == title);
        self.error = if title.chars().count() > MAX_NOTE_TITLE {
            Some(tr!("note-title-too-long", max = MAX_NOTE_TITLE))
        } else if text.chars().count() > MAX_NOTE_TEXT {
            Some(tr!("note-text-too-long", max = MAX_NOTE_TEXT))
        } else if self.editing == Some(Editing::New) && is_known {
            // It would be replaced without a word.
            Some(tr!("name-taken", name = title.as_str()))
        } else {
            None
        };
        if self.error.is_none() {
            self.act(Action::SaveNote { title, text }, cx);
        }
        cx.notify();
    }

    fn act(&self, action: Action, cx: &mut Context<Self>) {
        self.conversation.update(cx, |conversation, cx| {
            conversation.change(Change::Act(vec![action]), cx);
        });
    }

    fn confirm_deletion(&self, title: String, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let question = tr!("note-delete-question", title = title.as_str());
        let text = tr!("note-delete-help", name = self.name.as_str());
        let forget = move |_: &mut Window, cx: &mut App| {
            let title = title.clone();
            // Fails if the dialog was closed.
            let _ = this.update(cx, |this, cx| this.act(Action::DeleteNote { title }, cx));
        };
        confirm(question, text, tr!("delete"), forget, window, cx);
    }

    fn note(&self, index: usize, note: &Note, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let is_acting = self.conversation.read(cx).is_acting();
        let (edited, deleted) = (note.clone(), note.title.clone());
        h_flex()
            .items_start()
            .gap_3()
            .p_3()
            .rounded(px(10.0))
            .border_1()
            .border_color(theme.border)
            .bg(colors::colleague_message(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(note.title.clone()),
                    )
                    .child(note.text.clone())
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(labels::remembered(note, &self.name)),
                    ),
            )
            .child(
                Button::new(("edit-note", index))
                    .debug_selector(move || format!("edit-note-{index}"))
                    .ghost()
                    .small()
                    .icon(IconName::Pencil)
                    .tooltip(tr!("note-edit"))
                    .disabled(is_acting)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit(Some(edited.clone()), window, cx);
                    })),
            )
            .child(
                Button::new(("delete-note", index))
                    .debug_selector(move || format!("delete-note-{index}"))
                    .ghost()
                    .small()
                    .icon(IconName::Trash)
                    .tooltip(tr!("delete"))
                    .disabled(is_acting)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.confirm_deletion(deleted.clone(), window, cx);
                    })),
            )
            .into_any_element()
    }

    fn list(&self, cx: &Context<Self>) -> AnyElement {
        let conversation = self.conversation.read(cx);
        let is_loaded = conversation.details().is_some();
        let notes = self.notes(cx);
        let count = notes.len();
        let empty = match is_loaded {
            false if conversation.error().is_some() => None,
            false => Some(tr!("loading")),
            true if count == 0 => Some(tr!("memory-empty", name = self.name.as_str())),
            true => None,
        };
        let cards: Vec<_> = notes
            .iter()
            .enumerate()
            .map(|(index, note)| self.note(index, note, cx))
            .collect();
        v_flex()
            .gap_4()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr!("memory-help")),
            )
            .children(conversation.error().map(error_alert))
            .children(empty)
            .child(
                v_flex()
                    .id("notes")
                    .max_h(px(380.0))
                    .overflow_y_scroll()
                    .gap_2()
                    .children(cards),
            )
            .children(self.error(cx))
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .children(
                                (count > 0)
                                    .then(|| tr!("memory-count", count = count, max = MAX_NOTES)),
                            ),
                    )
                    .child(
                        Button::new("add-note")
                            .debug_selector(|| "add-note".into())
                            .primary()
                            .icon(IconName::Plus)
                            .label(tr!("add"))
                            .disabled(!is_loaded || count >= MAX_NOTES)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.edit(None, window, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn form(&self, editing: Editing, cx: &Context<Self>) -> AnyElement {
        let is_saving = self.conversation.read(cx).is_acting();
        let is_incomplete = self.title.read(cx).value().trim().is_empty()
            || self.text.read(cx).value().trim().is_empty();
        v_flex()
            .gap_4()
            .child(
                v_flex().gap_1().child(tr!("note-title")).child(
                    Input::new(&self.title).disabled(is_saving || editing == Editing::Existing),
                ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(tr!("note-text"))
                    .child(
                        div()
                            .debug_selector(|| "note-text".into())
                            .child(Textarea::new(&self.text).disabled(is_saving)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr!("note-help", name = self.name.as_str())),
                    ),
            )
            .children(self.error(cx))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("cancel-note")
                            .debug_selector(|| "cancel-note".into())
                            .label(tr!("cancel"))
                            .disabled(is_saving)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.editing = None;
                                this.error = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("save-note")
                            .debug_selector(|| "save-note".into())
                            .primary()
                            .label(tr!("save"))
                            .disabled(is_saving || is_incomplete)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
            .into_any_element()
    }

    fn error(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let error = self.error.clone()?;
        Some(div().text_sm().text_color(cx.theme().warning).child(error))
    }
}

impl Render for MemoryDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.editing {
            Some(editing) => self.form(editing, cx),
            None => self.list(cx),
        }
    }
}
