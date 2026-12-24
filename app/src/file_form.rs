use std::cell::Cell;
use std::sync::Arc;

use client::Api;
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::dialog::DialogId;
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use uuid::Uuid;

use crate::i18n::tr;
use crate::labels;
use crate::state::{FileChange, change, join};

/// What is named or written.
#[derive(Debug, Clone)]
pub enum Purpose {
    NewProject,
    RenameProject {
        id: Uuid,
        name: String,
    },
    NewFolder {
        parent: String,
    },
    /// Of a file or a folder.
    Rename {
        path: String,
    },
    NewText {
        folder: String,
    },
    EditText {
        path: String,
        text: String,
    },
}

/// The folder that holds this path, and its name.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

impl Purpose {
    fn title(&self) -> String {
        match self {
            Self::NewProject => tr!("new-project"),
            Self::RenameProject { name, .. } => tr!("rename-title", name = name.as_str()),
            Self::NewFolder { .. } => tr!("new-folder"),
            Self::Rename { path } => tr!("rename-title", name = split(path).1),
            Self::NewText { .. } => tr!("new-text"),
            Self::EditText { path, .. } => split(path).1.to_owned(),
        }
    }

    /// The name to start from.
    fn name(&self) -> &str {
        match self {
            Self::RenameProject { name, .. } => name,
            Self::Rename { path } => split(path).1,
            _ => "",
        }
    }

    fn has_name(&self) -> bool {
        !matches!(self, Self::EditText { .. })
    }

    fn has_text(&self) -> bool {
        matches!(self, Self::NewText { .. } | Self::EditText { .. })
    }

    fn change(&self, name: String, text: String) -> FileChange {
        match self {
            Self::NewProject => FileChange::CreateProject { name },
            Self::RenameProject { id, .. } => FileChange::RenameProject { id: *id, name },
            Self::NewFolder { parent } => FileChange::CreateFolder {
                path: join(parent, &name),
            },
            Self::Rename { path } => FileChange::Move {
                from: path.clone(),
                to: join(split(path).0, &name),
            },
            Self::NewText { folder } => {
                let name = match name.contains('.') {
                    true => name,
                    false => format!("{name}.md"),
                };
                FileChange::Write {
                    path: join(folder, &name),
                    text,
                    known: None,
                }
            }
            Self::EditText { path, text: known } => FileChange::Write {
                path: path.clone(),
                text,
                known: Some(known.clone()),
            },
        }
    }
}

/// A dialog to name or write something in the workspace.
pub struct FileForm {
    api: Arc<dyn Api>,
    purpose: Purpose,
    name: Entity<InputState>,
    text: Entity<TextareaState>,
    is_saving: bool,
    error: Option<String>,
    dialog: Option<DialogId>,
}

/// Emitted once the change is made.
pub struct Done {
    pub change: FileChange,
    /// The folder to look at, if it is another one.
    pub folder: Option<String>,
}

impl EventEmitter<Done> for FileForm {}

impl FileForm {
    pub fn open(
        api: Arc<dyn Api>,
        purpose: Purpose,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let title = purpose.title();
        let width = match purpose.has_text() {
            true => px(680.0),
            false => px(440.0),
        };
        let form = cx.new(|cx| Self::new(api, purpose, window, cx));
        let content = form.clone();
        // The content may be drawn again: this must not move the cursor.
        let is_first = Cell::new(true);
        let dialog = window.open_dialog(cx, move |dialog, window, cx| {
            if is_first.replace(false) {
                content.update(cx, |form, cx| match form.purpose.has_name() {
                    true => form.name.update(cx, |name, cx| name.focus(window, cx)),
                    false => form.text.update(cx, |text, cx| text.focus(window, cx)),
                });
            }
            dialog
                .title(title.clone())
                .w(width)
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
        api: Arc<dyn Api>,
        purpose: Purpose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(purpose.name().to_owned(), window, cx);
            state
        });
        cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.save(window, cx),
            InputEvent::Change => this.edited(cx),
            _ => {}
        })
        .detach();
        let known = match &purpose {
            Purpose::EditText { text, .. } => text.clone(),
            _ => String::new(),
        };
        let text = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(12, 22);
            state.set_value(known, window, cx);
            state
        });
        cx.subscribe(&text, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.edited(cx);
            }
        })
        .detach();
        Self {
            api,
            purpose,
            name,
            text,
            is_saving: false,
            error: None,
            dialog: None,
        }
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.notify();
    }

    fn typed_name(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.typed_name(cx);
        if self.is_saving || (self.purpose.has_name() && name.is_empty()) {
            return;
        }
        // It would lead to another folder.
        let is_project = matches!(
            self.purpose,
            Purpose::NewProject | Purpose::RenameProject { .. }
        );
        if !is_project && name.contains(['/', '\\']) {
            self.error = Some(tr!("name-with-slash"));
            cx.notify();
            return;
        }
        let text = self.text.read(cx).value().to_string();
        let asked = self.purpose.change(name, text);
        self.is_saving = true;
        cx.notify();
        let changed = change(&self.api, asked.clone(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let changed = changed.await;
            // Fails if the dialog was closed: this is saved anyway.
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_saving = false;
                match changed {
                    Ok(folder) => {
                        this.close(window, cx);
                        cx.emit(Done {
                            change: asked,
                            folder,
                        });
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

impl Render for FileForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_name = self.purpose.has_name();
        let is_incomplete = has_name && self.typed_name(cx).is_empty();
        let name = has_name.then(|| {
            v_flex().gap_1().child(tr!("file-name")).child(
                div()
                    .debug_selector(|| "file-form-name".into())
                    .child(Input::new(&self.name).disabled(self.is_saving)),
            )
        });
        let text = self.purpose.has_text().then(|| {
            div()
                .debug_selector(|| "file-form-text".into())
                .child(Textarea::new(&self.text).disabled(self.is_saving))
        });
        v_flex()
            .gap_4()
            .children(name)
            .children(text)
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
                        Button::new("cancel-file")
                            .debug_selector(|| "cancel-file".into())
                            .label(tr!("cancel"))
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    )
                    .child(
                        Button::new("save-file")
                            .debug_selector(|| "save-file".into())
                            .primary()
                            .label(match self.is_saving {
                                true => tr!("saving"),
                                false => tr!("save"),
                            })
                            .disabled(self.is_saving || is_incomplete)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
