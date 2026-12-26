use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use chart::Part;
use client::Api;
use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, AnyElement, App, AppContext, BoxShadow, ClipboardEntry, ClipboardItem, Context, Entity,
    EventEmitter, ExternalPaths, Focusable, FontWeight, Image, InteractiveElement, IntoElement,
    ListAlignment, ParentElement, PathPromptOptions, Pixels, Render, SharedString,
    StatefulInteractiveElement, StyleRefinement, Styled, WeakEntity, Window, div, point, px,
};
use gpui_base::motion::{Interpolate, Transition, transition};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{
    Enter, Escape, IndentInline, InputEvent, MoveDown, MoveUp, Textarea, TextareaState,
};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use protocol::{Action, Entry, Event, Leave, Mission, MissionStatus, State};
use uuid::Uuid;

use crate::colleague_form::ColleagueForm;
use crate::components::{
    Arrival, Author, Content, Message, Pace, Reference, Typing, Usual, appear, avatar, avatar_size,
    command_notice, confirm, entrance, error_alert, file_icon, is_command, message, model_menu,
    presence, promises, raw_text, replying, request_fields, sprint as sprint_steps, suggestions,
    toast, toast_error, toast_warning, top_bar,
};
use crate::i18n::tr;
use crate::memory_dialog::MemoryDialog;
use crate::route::{Navigate, Route};
use crate::state::{
    Attached, Line, Live, Missions, Notice, Place, Projects, Thread, Unsent, attach,
    image_extension, is_waiting, name_of,
};
use crate::{computer, labels, site, theme as colors};

/// Widest that messages are, to be read without moving the head.
const WIDTH: Pixels = px(820.0);

/// How long the text field takes to show that it is used.
const FOCUS: Duration = Duration::from_millis(180);

/// A file that goes with the next message.
#[derive(Debug, Clone, PartialEq)]
enum Attachment {
    /// On this computer.
    Chosen(PathBuf),
    /// Copied from another app, with the name that it gets.
    Pasted(String, Arc<Image>),
    /// Already in the workspace.
    Sent(String),
}

impl Attachment {
    fn name(&self) -> String {
        match self {
            Self::Chosen(file) => name_of(file),
            Self::Pasted(name, _) => name.clone(),
            Self::Sent(path) => chart::file_name(path).to_owned(),
        }
    }
}

/// A channel, where the human writes to one or all colleagues.
pub struct ChannelScreen {
    api: Arc<dyn Api>,
    live: Entity<Live>,
    thread: Entity<Thread>,
    /// Knows the names of colleagues.
    missions: Entity<Missions>,
    draft: Entity<TextareaState>,
    attachments: Vec<Attachment>,
    /// Whether they are being sent, before the message.
    is_attaching: bool,
    /// Can be referred to in `draft`.
    projects: Entity<Projects>,
    /// Which of the suggested names is chosen by Enter.
    suggestion: usize,
    /// Whether the human closed the suggestions. They come back with the next letter.
    is_unhelped: bool,
    scroller: Entity<MessageScrollerState>,
    /// Those that `scroller` knows.
    lines: Vec<Line>,
    /// For each line, when it came if the human could see it.
    arrivals: Vec<Option<Arrival>>,
    /// The failures whose reason is shown, by position in the journal.
    unfolded: HashSet<usize>,
    /// Whether the first messages were shown: the next ones are new.
    is_ready: bool,
    /// Whether this screen is the current one.
    is_shown: bool,
    is_deleting: bool,
}

impl EventEmitter<Navigate> for ChannelScreen {}

impl ChannelScreen {
    pub fn new(
        api: Arc<dyn Api>,
        live: &Entity<Live>,
        missions: Entity<Missions>,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let thread = cx.new(|cx| Thread::new(Arc::clone(&api), live, place, cx));
        cx.observe_in(&thread, window, |this, _, window, cx| {
            this.show_lines(cx);
            this.mark_read(window, cx);
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| this.mark_read(window, cx))
            .detach();
        cx.subscribe_in(&thread, window, |this, _, Unsent(message), window, cx| {
            let mut texts = Vec::new();
            for part in chart::split(message) {
                match part {
                    Part::File(path) => this.attachments.push(Attachment::Sent(path.to_owned())),
                    Part::Text(text) | Part::Chart(_, text) => texts.push(text.trim()),
                }
            }
            this.draft.update(cx, |draft, cx| {
                // Something else may have been written meanwhile.
                let text = format!("{}\n{}", texts.join("\n"), draft.value());
                draft.set_value(text.trim().to_owned(), window, cx);
            });
        })
        .detach();
        cx.subscribe_in(&thread, window, |_, _, notice, window, cx| match notice {
            Notice::Failed(error) => toast_error(error, window, cx),
            Notice::Trusted(site) => toast(tr!("trusted", site = site.as_str()), window, cx),
            Notice::Unheard => toast_warning(tr!("unheard"), window, cx),
        })
        .detach();
        cx.observe(&missions, |_, _, cx| cx.notify()).detach();

        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder(tr!("write"))
        });
        cx.subscribe_in(&draft, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
            InputEvent::Change => this.typed(cx),
            _ => {}
        })
        .detach();
        // The cursor may have moved.
        cx.observe(&draft, |_, _, cx| cx.notify()).detach();
        let projects = cx.new(|_| Projects::new(Arc::clone(&api)));
        cx.observe(&projects, |_, _, cx| cx.notify()).detach();

        let scroller =
            cx.new(|cx| MessageScrollerState::new(0, cx).with_alignment(ListAlignment::Bottom));
        cx.observe(&scroller, |_, _, cx| cx.notify()).detach();
        Self {
            api,
            live: live.clone(),
            thread,
            missions,
            draft,
            attachments: Vec::new(),
            is_attaching: false,
            projects,
            suggestion: 0,
            is_unhelped: false,
            scroller,
            lines: Vec::new(),
            arrivals: Vec::new(),
            unfolded: HashSet::new(),
            is_ready: false,
            is_shown: false,
            is_deleting: false,
        }
    }

    /// Must be called when this becomes the current screen: messages are then
    /// read, and the cursor is in the text field.
    pub fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_shown = true;
        self.draft.update(cx, |draft, cx| draft.focus(window, cx));
        self.mark_read(window, cx);
    }

    /// Sends a message written elsewhere, without what is being written here.
    pub fn say(&mut self, text: String, cx: &mut Context<Self>) {
        self.thread.update(cx, |thread, cx| thread.say(text, cx));
    }

    /// Must be called when the language changes.
    pub fn translate(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.update(cx, |draft, cx| {
            draft.set_placeholder(tr!("write"), window, cx);
        });
    }

    /// Must be called when another screen replaces this one.
    pub fn leave(&mut self) {
        self.is_shown = false;
    }

    /// Asks to confirm, as this can't be undone.
    fn confirm_deletion(&self, colleague: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let missions = self.missions.read(cx);
        let name = missions.colleague_name(colleague);
        let title = tr!("delete-question", name = labels::name(name));
        let text = tr!("delete-help", missions = missions.count_ongoing(colleague));
        let this = cx.weak_entity();
        let delete = move |window: &mut Window, cx: &mut App| {
            // Fails if the colleague was deleted elsewhere.
            let _ = this.update(cx, |this, cx| this.delete(colleague, window, cx));
        };
        confirm(title, text, tr!("delete"), delete, window, cx);
    }

    /// The app then leaves this screen, as the colleague no longer exists.
    fn delete(&mut self, colleague: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_deleting {
            return;
        }
        self.is_deleting = true;
        cx.notify();
        let name = channel_name(self.thread.read(cx).place(), &self.missions, cx);
        let deleted = self
            .missions
            .update(cx, |missions, cx| missions.delete_colleague(colleague, cx));
        cx.spawn_in(window, async move |this, cx| {
            let result = deleted.await;
            // Fails if the window was closed.
            let _ = cx.update(|window, cx| match &result {
                Ok(()) => toast(tr!("colleague-deleted", name = name.as_str()), window, cx),
                Err(error) => toast_error(error, window, cx),
            });
            // Fails if this is done.
            let _ = this.update(cx, |this, cx| {
                this.is_deleting = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// Unless the human can't see messages.
    fn mark_read(&self, window: &Window, cx: &mut Context<Self>) {
        if self.is_shown && window.is_window_active() {
            self.thread.update(cx, |thread, cx| thread.mark_read(cx));
        }
    }

    /// Only replaces lines that changed, not to move the others.
    fn show_lines(&mut self, cx: &mut Context<Self>) {
        let new = self.thread.read(cx).lines().to_vec();
        let old = &self.lines;
        let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let end = old[start..]
            .iter()
            .rev()
            .zip(new[start..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (replaced, count) = (start..old.len() - end, new.len() - end - start);
        let is_new = self.is_ready && end == 0;
        self.is_ready |= self.thread.read(cx).is_loaded();
        if !replaced.is_empty() || count > 0 {
            self.scroller.update(cx, |scroller, cx| {
                scroller.splice(replaced.clone(), count, cx);
            });
            // One that is now sent did not just come.
            let kept: Vec<_> = self.arrivals[replaced.clone()].to_vec();
            let added = (0..).map(|rank| is_new.then(|| Arrival::nth(rank)));
            let arrivals: Vec<_> = kept.into_iter().chain(added).take(count).collect();
            self.arrivals.splice(replaced, arrivals);
            self.lines = new;
        }
        cx.notify();
    }

    /// Shows or hides the details of what a colleague did.
    fn unfold(&mut self, index: usize, position: usize, cx: &mut Context<Self>) {
        if !self.unfolded.remove(&position) {
            self.unfolded.insert(position);
        }
        // Its height changes.
        self.scroller
            .update(cx, |scroller, cx| scroller.splice(index..index + 1, 1, cx));
        cx.notify();
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        self.suggestion = 0;
        self.is_unhelped = false;
        let typing = self.typing(cx);
        // Only when the name begins.
        if typing.is_some_and(|it| it.reference == Reference::Project && it.range.len() == 1) {
            self.projects
                .update(cx, |projects, cx| projects.refresh(cx));
        }
        cx.notify();
    }

    /// The name that is being written.
    fn typing(&self, cx: &App) -> Option<Typing> {
        let draft = self.draft.read(cx);
        let typing = Typing::find(&draft.value(), draft.cursor())?;
        // Nobody else reads a private conversation.
        let is_general = self.thread.read(cx).place() == Place::General;
        (is_general || typing.reference == Reference::Project).then_some(typing)
    }

    /// The names that it can be, unless there are none.
    fn suggested(&self, cx: &App) -> Option<(Typing, Vec<String>)> {
        let typing = self.typing(cx).filter(|_| !self.is_unhelped)?;
        let names = match typing.reference {
            Reference::Colleague => {
                let colleagues = self.missions.read(cx).colleagues().iter();
                typing.suggest(colleagues.map(|colleague| colleague.name.as_str()))
            }
            Reference::Project => {
                let names = self.projects.read(cx).names().iter();
                typing.suggest(names.map(String::as_str))
            }
        };
        (!names.is_empty()).then_some((typing, names))
    }

    /// Writes the whole name.
    fn choose(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(typing) = self.typing(cx) else {
            return;
        };
        self.draft.update(cx, |draft, cx| {
            let is_spaced = draft.value()[typing.range.end..].starts_with(char::is_whitespace);
            let space = if is_spaced { "" } else { " " };
            let text = format!("{}{name}{space}", typing.reference.sign());
            draft.set_selected_range(typing.range, cx);
            draft.replace(text, window, cx);
            draft.focus(window, cx);
        });
        self.is_unhelped = true;
        cx.notify();
    }

    /// Writes the selected name. Returns `false` if there is none.
    fn choose_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((_, names)) = self.suggested(cx) else {
            return false;
        };
        self.choose(&names[self.suggestion.min(names.len() - 1)], window, cx);
        true
    }

    /// Selects the next name, or the previous one.
    fn select(&mut self, is_next: bool, cx: &mut Context<Self>) {
        if let Some((_, names)) = self.suggested(cx) {
            let step = if is_next { 1 } else { names.len() - 1 };
            self.suggestion = (self.suggestion + step) % names.len();
            // The cursor stays where it is.
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_attaching || self.is_empty(cx) {
            return;
        }
        let is_ready = |attachment: &Attachment| matches!(attachment, Attachment::Sent(_));
        if !self.attachments.iter().all(is_ready) {
            self.send_attachments(window, cx);
            return;
        }
        let mut text = self.draft.read(cx).value().trim().to_owned();
        for attachment in self.attachments.drain(..) {
            if let Attachment::Sent(path) = attachment {
                text.push_str(&format!("\n\n```file\n{path}\n```"));
            }
        }
        let text = text.trim().to_owned();
        self.draft
            .update(cx, |draft, cx| draft.set_value("", window, cx));
        self.thread.update(cx, |thread, cx| thread.say(text, cx));
        self.scroller
            .update(cx, |scroller, cx| scroller.scroll_to_end(cx));
    }

    /// Whether there is nothing to send.
    fn is_empty(&self, cx: &App) -> bool {
        self.attachments.is_empty() && self.draft.read(cx).value().trim().is_empty()
    }

    fn add_attachments(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        // The message is already leaving with the others.
        if self.is_attaching {
            return;
        }
        for file in files.into_iter().map(Attachment::Chosen) {
            if !self.attachments.contains(&file) {
                self.attachments.push(file);
            }
        }
        cx.notify();
    }

    /// Adds the files or the image that were copied. Returns `false` if there are none, for
    /// the text to be written instead.
    fn paste(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        let files = item.entries().iter().filter_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(files) => Some(files.paths().to_vec()),
            _ => None,
        });
        let files: Vec<_> = files.flatten().collect();
        if !files.is_empty() {
            self.add_attachments(files, cx);
            return true;
        }
        // Spreadsheets and web pages also give their text as an image.
        if item.text().is_some_and(|text| !text.trim().is_empty()) {
            return false;
        }
        let image = item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::Image(image) if !image.bytes.is_empty() => Some(image),
            _ => None,
        });
        let Some(image) = image else {
            return false;
        };
        let is_known =
            |it: &Attachment| matches!(it, Attachment::Pasted(_, it) if it.bytes == image.bytes);
        if !self.is_attaching && !self.attachments.iter().any(is_known) {
            let time = labels::file_time(Timestamp::now());
            let extension = image_extension(image.format);
            let name = format!("{}.{extension}", tr!("pasted-image", time = time));
            let image = Arc::new(image.clone());
            self.attachments.push(Attachment::Pasted(name, image));
            cx.notify();
        }
        true
    }

    fn choose_attachments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            // Otherwise the human gave up.
            if let Ok(Ok(Some(files))) = chosen.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.add_attachments(files, cx);
                    this.draft.update(cx, |draft, cx| draft.focus(window, cx));
                });
            }
        })
        .detach();
    }

    /// Puts the files in the workspace, then sends the message if they are all there.
    fn send_attachments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_attaching = true;
        cx.notify();
        let api = Arc::clone(&self.api);
        let attachments = self.attachments.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut failures = Vec::new();
            for (index, attachment) in attachments.into_iter().enumerate() {
                let name = attachment.name();
                let attached = match attachment {
                    Attachment::Chosen(file) => Attached::File(file),
                    Attachment::Pasted(name, image) => Attached::Image(name, image),
                    Attachment::Sent(_) => continue,
                };
                let Ok(sending) = cx.update(|_, cx| attach(&api, attached, cx)) else {
                    return;
                };
                match sending.await {
                    Ok(path) => {
                        // Not sent again if another one fails.
                        let _ = this.update(cx, |this, _| {
                            this.attachments[index] = Attachment::Sent(path);
                        });
                    }
                    Err(error) => failures.push((name, error)),
                }
            }
            // Fails if the screen was closed.
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_attaching = false;
                for (name, error) in &failures {
                    let reason = labels::file_error(error);
                    let text = tr!("file-not-added", name = name.as_str(), reason = reason);
                    toast_warning(text, window, cx);
                }
                if failures.is_empty() {
                    this.send(window, cx);
                }
                if this.is_shown {
                    this.draft.update(cx, |draft, cx| draft.focus(window, cx));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The files that go with the message, above it.
    fn attachments(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let theme = cx.theme();
        let files = self.attachments.iter().enumerate().map(|(index, file)| {
            let name = file.name();
            let id = SharedString::from(format!("attached-{name}"));
            let chip = h_flex()
                .debug_selector(move || format!("attachment-{index}"))
                .max_w(px(260.0))
                .gap_2()
                .pl_3()
                .pr_1()
                .py_1()
                .rounded_full()
                .bg(theme.foreground.opacity(0.07))
                .text_sm()
                .child(file_icon(&name, px(16.0), cx))
                .child(div().min_w_0().truncate().child(name))
                .child(
                    Button::new(("detach", index))
                        .debug_selector(move || format!("detach-{index}"))
                        .ghost()
                        .xsmall()
                        .rounded_full()
                        .icon(IconName::X)
                        .tooltip(tr!("detach"))
                        .disabled(self.is_attaching)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.attachments.remove(index);
                            cx.notify();
                        })),
                );
            appear(id, chip)
        });
        let files: Vec<_> = files.collect();
        (!files.is_empty()).then(|| h_flex().flex_wrap().gap_2().px_1().pt_1().children(files))
    }

    fn leave_of(&self, colleague: Uuid, cx: &App) -> Option<Leave> {
        self.missions.read(cx).colleague(colleague)?.leave
    }

    fn header(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let thread = self.thread.read(cx);
        let place = thread.place();
        let busy = match place {
            Place::General => None,
            Place::Private { colleague, .. } => self.missions.read(cx).busy(colleague),
        };
        let details: Option<String> = match (place, thread.mission()) {
            (Place::General, _) => Some(tr!("general-help")),
            (_, Some(mission)) if mission.status == MissionStatus::Paused => {
                Some(labels::status(mission.status))
            }
            (Place::Private { colleague, .. }, mission)
                if !mission.is_some_and(is_waiting) && self.leave_of(colleague, cx).is_some() =>
            {
                self.leave_of(colleague, cx).map(labels::leave)
            }
            (_, mission) => match busy {
                // It needs the human first.
                Some(sprint) if !mission.is_some_and(is_waiting) => Some(labels::busy(sprint)),
                _ => mission.and_then(labels::state),
            },
        };
        let details = match self.is_deleting {
            true => Some(tr!("deleting")),
            false => details,
        };
        let name = channel_name(place, &self.missions, cx);
        let face = match place {
            Place::General => h_flex()
                .size(avatar_size())
                .justify_center()
                .rounded_full()
                .bg(cx.theme().muted)
                .child(Icon::new(IconName::MessageSquare).small())
                .into_any_element(),
            Place::Private { colleague, .. } => avatar(
                &author(colleague, self.missions.read(cx)),
                avatar_size(),
                cx,
            )
            .into_any_element(),
        };
        let presence = thread.mission().map(|mission| {
            div()
                .absolute()
                .right(px(-3.0))
                .bottom(px(-3.0))
                // Cut out of the avatar.
                .p(px(2.0))
                .rounded_full()
                .bg(cx.theme().background)
                .child(presence(mission, busy.is_some(), cx))
        });

        top_bar(
            h_flex()
                .w_full()
                .gap_3()
                .child(div().relative().flex_none().child(face).children(presence))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(name),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .children(details),
                        ),
                )
                .children(self.actions(place, cx))
                .into_any_element(),
            cx,
        )
    }

    /// What can be done with a colleague.
    fn actions(&self, place: Place, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let Place::Private {
            colleague,
            conversation,
        } = place
        else {
            return None;
        };
        let this = cx.weak_entity();
        // Builds an entry of the menu.
        let item = move |name: &'static str,
                         label: String,
                         run: fn(&mut Self, Place, Uuid, Uuid, &mut Window, &mut Context<Self>)| {
            let this = this.clone();
            let shown = label.clone();
            PopupMenuItem::element(move |_, cx| {
                let entry = div().debug_selector(|| name.into()).child(shown.clone());
                match name {
                    "delete" => entry.text_color(cx.theme().danger),
                    _ => entry,
                }
            })
            .accessibility_label(label)
            .on_click(move |_, window, cx| {
                // Fails if the colleague was deleted elsewhere.
                let _ = this.update(cx, |this, cx| {
                    run(this, place, colleague, conversation, window, cx);
                });
            })
        };
        Some(
            Button::new("actions")
                .debug_selector(|| "actions".into())
                .ghost()
                .icon(IconName::Ellipsis)
                .tooltip(tr!("actions"))
                .disabled(self.is_deleting)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    menu.item(item(
                        "configure",
                        tr!("configure"),
                        |this, _, id, _, window, cx| {
                            let colleague = this.missions.read(cx).colleague(id).cloned();
                            if colleague.is_some() {
                                ColleagueForm::open(this.missions.clone(), colleague, window, cx);
                            }
                        },
                    ))
                    .item(item(
                        "memory",
                        tr!("memory"),
                        |this, place, _, id, window, cx| {
                            let name = channel_name(place, &this.missions, cx).to_string();
                            let api = Arc::clone(&this.api);
                            MemoryDialog::open(api, &this.live, id, name, window, cx);
                        },
                    ))
                    .item(item("journal", tr!("journal"), |_, place, _, id, _, cx| {
                        cx.emit(Navigate(Route::Conversation { id, place }));
                    }))
                    .separator()
                    .item(item(
                        "delete",
                        tr!("delete-ask"),
                        |this, _, id, _, window, cx| {
                            this.confirm_deletion(id, window, cx);
                        },
                    ))
                }),
        )
    }

    fn messages(&self, cx: &Context<Self>) -> AnyElement {
        let thread = self.thread.read(cx);
        if self.lines.is_empty() {
            if thread.is_loaded() {
                return self.welcome(thread.place(), cx);
            }
            let text = match thread.error() {
                // It says enough.
                Some(_) => String::new(),
                None => tr!("loading"),
            };
            return div()
                .flex_1()
                .p_6()
                .child(muted(text, cx))
                .into_any_element();
        }

        let this = cx.entity().downgrade();
        let messages =
            MessageScroller::new("messages", self.scroller.clone(), move |index, _, cx| {
                let line = this
                    .upgrade()
                    .and_then(|entity| entity.read(cx).line(index, &this, cx));
                div().w_full().children(line)
            })
            .with_row_style(StyleRefinement::default().pb(px(0.0)))
            .with_jump_button_label(tr!("last-message"))
            .with_bottom_fade(cx.theme().background);
        // Another one when the conversation changes.
        appear("conversation", div().flex_1().min_h_0().child(messages)).into_any_element()
    }

    /// Instead of messages, when there is none.
    fn welcome(&self, place: Place, cx: &App) -> AnyElement {
        let name = channel_name(place, &self.missions, cx);
        let (face, text) = match place {
            Place::General => (None, tr!("no-message")),
            Place::Private { colleague, .. } => (
                Some(avatar(
                    &author(colleague, self.missions.read(cx)),
                    colors::scaled(72.0),
                    cx,
                )),
                tr!("say-hello", name = name.as_str()),
            ),
        };
        let welcome = v_flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap_4()
            .children(face)
            .child(muted(text, cx));
        appear("welcome", welcome).into_any_element()
    }

    /// A line, under the day if it is the first one of it.
    fn line(&self, index: usize, this: &WeakEntity<Self>, cx: &App) -> Option<AnyElement> {
        let line = self.lines.get(index)?;
        let previous = index.checked_sub(1).and_then(|index| self.lines.get(index));
        let is_next = previous.is_some_and(|previous| follows(previous, line));
        let is_activity = |line: &Line| matches!(line, Line::Activity(_));
        let space = match previous {
            _ if is_next && is_activity(line) => 4.0,
            _ if is_next => 10.0,
            Some(previous) if is_activity(previous) || is_activity(line) => 14.0,
            _ => 24.0,
        };
        let day = day(line);
        let separator = previous
            .is_none_or(|previous| self::day(previous) != day)
            .then(|| day_separator(labels::day(day, today()), cx));

        let row = v_flex()
            .w_full()
            .max_w(WIDTH)
            .mx_auto()
            // The list adds as much, to be aligned with the text field.
            .px_3()
            .pt(px(space))
            .when(index + 1 == self.lines.len(), |row| row.pb_4())
            .children(separator)
            .child(self.line_content(index, line, is_next, this, cx))
            .into_any_element();
        let arrival = self.arrivals.get(index).and_then(Option::as_ref);
        let side = match line {
            Line::Message { author: None, .. } => px(24.0),
            _ => px(-12.0),
        };
        Some(entrance(arrival, side, row, cx))
    }

    fn line_content(
        &self,
        index: usize,
        line: &Line,
        is_next: bool,
        this: &WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let named = |id| author(id, self.missions.read(cx));
        let id = ("message", index).into();
        match line {
            Line::Report {
                author,
                at,
                mission,
                objective,
                report,
            } => {
                let open = mission_link(index, *mission, objective, this, cx);
                let report = Message {
                    id,
                    author: Some(named(*author)),
                    at: Some(*at),
                    content: Content::Text(&labels::report(report)),
                    is_next,
                    footer: Some(open),
                };
                message(report, cx).into_any_element()
            }
            Line::Sprint {
                author,
                at,
                mission,
                sprint,
            } => {
                let doer = match mission {
                    Some((id, _)) => self.missions.read(cx).mission(*id),
                    None => self.thread.read(cx).mission(),
                };
                let open = mission
                    .as_ref()
                    .map(|(id, objective)| mission_link(index, *id, objective, this, cx));
                let steps = Message {
                    id,
                    author: Some(named(*author)),
                    at: Some(*at),
                    content: Content::Element(
                        sprint_steps(("sprint", index).into(), sprint, Pace::of(doer), cx)
                            .into_any_element(),
                    ),
                    is_next,
                    footer: open,
                };
                message(steps, cx).into_any_element()
            }
            Line::Message { author, at, text } => {
                let said = Message {
                    id,
                    author: author.map(named),
                    at: *at,
                    content: Content::Text(text),
                    is_next,
                    footer: None,
                };
                message(said, cx).into_any_element()
            }
            Line::Activity(entries) => self.activity(index, entries, this, cx),
        }
    }

    /// What a colleague did. A click tells why it failed, or on what it did the same thing
    /// several times.
    fn activity(
        &self,
        index: usize,
        entries: &[Entry],
        this: &WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let (Some(first), Some(entry)) = (entries.first(), entries.last()) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let mut done = labels::activity(&entry.event);
        let mut targets = String::new();
        if entries.len() > 1 {
            done = tr!("activity-times", activity = done, count = entries.len());
            targets = labels::targets(entries);
        }
        let line = h_flex()
            .gap_3()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(
                // Under the avatars.
                h_flex()
                    .flex_none()
                    .w(avatar_size())
                    .justify_center()
                    .child(div().size(px(5.0)).rounded_full().bg(theme.input)),
            )
            .child(done)
            .child(labels::hour(entry.at));
        let mut details = match entry.event {
            Event::SkillFailed { .. } | Event::BrainFailed { .. } => labels::event(&entry.event).1,
            _ => vec![targets.as_str()],
        };
        details.retain(|text| !text.trim().is_empty());
        if details.is_empty() {
            return line.into_any_element();
        }

        // The last one changes while the agent goes on.
        let position = first.position;
        let is_unfolded = self.unfolded.contains(&position);
        let icon = match is_unfolded {
            true => IconName::ChevronDown,
            false => IconName::ChevronRight,
        };
        let (this, hover) = (this.clone(), theme.foreground);
        let line = line
            .id(("failure", position))
            .debug_selector(move || format!("failure-{index}"))
            .cursor_pointer()
            .hover(move |style| style.text_color(hover))
            .on_click(move |_, _, cx| {
                // Fails if the channel was closed.
                let _ = this.update(cx, |this, cx| this.unfold(index, position, cx));
            })
            .child(Icon::new(icon).xsmall());
        // What was asked may be as long as a file.
        let details = details.into_iter().enumerate().map(|(rank, text)| {
            div()
                .id(SharedString::from(format!("reason-{position}-{rank}")))
                .debug_selector(move || format!("reason-{index}-{rank}"))
                .max_h(px(160.0))
                .overflow_y_scroll()
                .child(raw_text(text.to_owned().into(), cx))
        });
        v_flex()
            .items_start()
            .gap_1()
            .child(line)
            .when(is_unfolded, |line| {
                let details = v_flex().w_full().gap_1().children(details);
                // Aligned with the messages.
                line.child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .child(div().flex_none().w(avatar_size()))
                        .child(div().flex_1().min_w_0().child(details)),
                )
            })
            .into_any_element()
    }

    /// What the agent wants to do, if it needs an approval.
    fn request(&self, mission: &Mission, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let State::AwaitingApproval {
            request,
            skill,
            input,
        } = &mission.state
        else {
            return None;
        };
        let request = *request;
        let missions = self.missions.read(cx);
        let name = mission
            .colleague_id
            .and_then(|id| missions.colleague_name(id));
        let (title, fields) = labels::approval(name, skill, input, |id| missions.objective(id));
        let button = |name: &'static str, label: String, action: Action| {
            Button::new(name)
                .debug_selector(|| name.into())
                .label(label)
                .rounded_full()
                .disabled(self.thread.read(cx).is_acting())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let action = action.clone();
                    this.thread.update(cx, |thread, cx| thread.act(action, cx));
                }))
        };
        let trust = site::requested(skill, input).map(|site| {
            Button::new("trust")
                .debug_selector(|| "trust".into())
                .label(tr!("trust", site = site.as_str()))
                .rounded_full()
                .disabled(self.thread.read(cx).is_acting())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let site = site.clone();
                    this.thread
                        .update(cx, |thread, cx| thread.trust(site, request, cx));
                }))
        });
        let is_refused = computer::is_refused(skill, cx);
        let approve = Action::Approve { request };
        let deny = Action::Deny {
            request,
            reason: tr!("denied"),
        };

        Some(appear(
            // Another one comes in too.
            ("request", request),
            v_flex()
                .flex_none()
                .p_5()
                .gap_3()
                .rounded(px(24.0))
                .bg(colors::request(cx))
                .child(
                    h_flex()
                        .gap_2()
                        .items_start()
                        .child(
                            Icon::new(IconName::Hand)
                                .flex_none()
                                .mt(px(3.0))
                                .text_color(cx.theme().warning),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_weight(FontWeight::MEDIUM)
                                .child(title),
                        ),
                )
                .child(
                    div()
                        .id(("input", request))
                        // A command must be read whole.
                        .when(!is_command(mission), |it| it.max_h(px(220.0)))
                        .overflow_y_scroll()
                        .child(request_fields(fields, cx)),
                )
                .children(command_notice(mission, cx))
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            button("approve", tr!("approve"), approve)
                                .primary()
                                .when(is_refused, |button| button.disabled(true)),
                        )
                        .children(trust)
                        .child(button("deny", tr!("deny"), deny).ghost()),
                ),
        ))
    }

    /// The model of the conversation, and those it could rely on.
    fn model(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let Place::Private {
            colleague,
            conversation,
        } = self.thread.read(cx).place()
        else {
            return None;
        };
        let missions = self.missions.read(cx);
        let known = missions.colleague(colleague)?;
        let entity = self.missions.clone();
        let choose = move |model, window: &mut Window, cx: &mut App| {
            let chosen = entity.update(cx, |missions, cx| {
                missions.choose_model(conversation, model, cx)
            });
            window
                .spawn(cx, async move |cx| {
                    if let Err(error) = chosen.await {
                        // Fails if the window was closed.
                        let _ = cx.update(|window, cx| toast_error(&error, window, cx));
                    }
                })
                .detach();
        };
        model_menu(
            "conversation-model",
            known.conversation.model.as_deref(),
            Usual::Colleague(known.model.as_deref()),
            missions.models(),
            Rc::new(choose),
        )
    }

    fn composer(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_empty = self.is_empty(cx);
        let is_focused = self.draft.focus_handle(cx).is_focused(window);
        let mut follow = |id: &'static str, is_on: bool| {
            let target = if is_on { 1.0 } else { 0.0 };
            transition(id, target, Transition::new(FOCUS), window, cx)
        };
        let glow: f32 = follow("glow", is_focused);
        let filled: f32 = follow("filled", !is_empty);
        let theme = cx.theme();
        let shadow = |color, y: f32, blur: f32, spread: f32| BoxShadow {
            color,
            offset: point(px(0.0), px(y)),
            blur_radius: px(blur),
            spread_radius: px(spread),
            inset: false,
        };
        let shadows = vec![
            shadow(gpui::black().opacity(0.12), 4.0, 16.0, 0.0),
            shadow(theme.ring.opacity(0.22 * glow), 0.0, 0.0, 3.0 * glow),
        ];
        let suggested = self.suggested(cx).filter(|_| is_focused);
        let suggested = suggested.map(|(typing, names)| {
            let this = cx.weak_entity();
            let choose = move |name: &str, window: &mut Window, cx: &mut App| {
                // Fails if the screen was closed.
                let _ = this.update(cx, |this, cx| this.choose(name, window, cx));
            };
            suggestions(typing.reference, &names, self.suggestion, choose, cx)
        });
        v_flex()
            .relative()
            .gap_1()
            // Before the text field, which would send the message or move the cursor.
            .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
                if !enter.shift && this.choose_selected(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.choose_selected(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.select(false, cx)))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.select(true, cx)))
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                if this.suggested(cx).is_some() {
                    this.is_unhelped = true;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .children(suggested)
            .child(
                v_flex()
                    .gap_1()
                    .p(px(8.0))
                    .rounded(px(24.0))
                    .border_1()
                    .border_color(theme.border.interpolate(&theme.ring, glow))
                    .bg(colors::field(cx))
                    .shadow(shadows)
                    .children(self.attachments(cx))
                    .child(
                        h_flex()
                            .items_end()
                            .gap_2()
                            .child(
                                Button::new("attach")
                                    .debug_selector(|| "attach".into())
                                    .ghost()
                                    .rounded_full()
                                    .icon(IconName::Paperclip)
                                    .tooltip(tr!("attach"))
                                    .disabled(self.is_attaching)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.choose_attachments(window, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "draft".into())
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        Textarea::new(&self.draft)
                                            .on_paste({
                                                let this = cx.weak_entity();
                                                move |item, _, cx| {
                                                    this.update(cx, |this, cx| this.paste(item, cx))
                                                        .unwrap_or(false)
                                                }
                                            })
                                            .appearance(false)
                                            .disabled(self.is_attaching),
                                    ),
                            )
                            .child(
                                Button::new("send")
                                    .debug_selector(|| "send".into())
                                    .primary()
                                    .rounded_full()
                                    // Lights up once there is something to send.
                                    .opacity(0.5 + 0.5 * filled)
                                    .icon(IconName::ArrowUp)
                                    .tooltip(tr!("send"))
                                    .loading(self.is_attaching)
                                    .disabled(is_empty || self.is_attaching)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.send(window, cx)),
                                    ),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .px_2()
                    .gap_2()
                    .text_color(theme.muted_foreground)
                    .children(self.model(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_2()
                            .truncate()
                            .text_xs()
                            .opacity(filled)
                            .child(tr!("write-help")),
                    ),
            )
    }
}

impl Render for ChannelScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let composer = self.composer(window, cx).into_any_element();
        let thread = self.thread.read(cx);
        let older = thread.has_older().then(|| {
            h_flex().flex_none().justify_center().pt_2().child(
                Button::new("older")
                    .ghost()
                    .label(tr!("older-messages"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.thread.update(cx, |thread, cx| thread.load_older(cx));
                    })),
            )
        });
        let is_paused = thread
            .mission()
            .is_some_and(|mission| mission.status == MissionStatus::Paused);
        let missions = self.missions.read(cx);
        let is_away = match thread.place() {
            Place::General => false,
            Place::Private { colleague, .. } => self.leave_of(colleague, cx).is_some(),
        };
        let notice = match (is_paused, is_away) {
            (true, _) => Some(tr!("conversation-paused")),
            (_, true) => {
                let name = channel_name(thread.place(), &self.missions, cx);
                Some(tr!("conversation-away", name = name))
            }
            // A message is enough to call them back.
            _ => missions.is_everyone_away().then(|| tr!("everyone-away")),
        };
        let notice = notice.map(|text| notice_line(text, is_away || !is_paused, cx));
        // Near the limit, telling it once is enough.
        let budget = missions
            .budget_alert()
            .filter(|alert| alert.is_reached() || thread.place() == Place::General)
            .map(|alert| budget_line(labels::budget_alert(alert), cx));
        let promises = match (thread.place(), thread.mission()) {
            (Place::Private { .. }, Some(mission)) => promises(&mission.promises, cx),
            _ => None,
        };
        let missions = self.missions.read(cx);
        let authors = thread.replying(missions);
        let replying = (!authors.is_empty()).then(|| {
            let named: Vec<_> = authors.iter().map(|id| author(*id, missions)).collect();
            replying(&named, thread.place() == Place::General, cx)
        });

        let over = cx.theme().drop_target;
        v_flex()
            .id("channel")
            .debug_selector(|| "channel".into())
            .size_full()
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(over))
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                this.add_attachments(files.paths().to_vec(), cx);
                this.draft.update(cx, |draft, cx| draft.focus(window, cx));
            }))
            .child(self.header(cx))
            .children(older)
            .child(self.messages(cx))
            .child(
                v_flex()
                    .flex_none()
                    .w_full()
                    .max_w(WIDTH + px(24.0))
                    .mx_auto()
                    .px_6()
                    .pt_2()
                    .pb_3()
                    .gap_3()
                    .children(replying)
                    .children(thread.error().map(error_alert))
                    .children(notice)
                    .children(budget)
                    .children(
                        thread
                            .mission()
                            .and_then(|mission| self.request(mission, cx)),
                    )
                    .children(promises)
                    .child(composer),
            )
    }
}

/// Opens the mission that a message comes from.
fn mission_link(
    index: usize,
    mission: Uuid,
    objective: &str,
    this: &WeakEntity<ChannelScreen>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (this, hover) = (this.clone(), theme.foreground);
    h_flex()
        .id(("mission", index))
        .debug_selector(move || format!("report-{index}"))
        .max_w_full()
        .mt_2()
        .px_3()
        .py_1()
        .gap_2()
        .rounded_full()
        .bg(theme.muted)
        .text_xs()
        .text_color(theme.muted_foreground)
        .cursor_pointer()
        .hover(move |style| style.text_color(hover))
        .on_click(move |_, _, cx| {
            // Fails if the channel was closed.
            let _ = this.update(cx, |_, cx| {
                cx.emit(Navigate(Route::Mission(mission)));
            });
        })
        .child(Icon::new(IconName::ListTodo).xsmall())
        .child(div().min_w_0().truncate().child(labels::mission(objective)))
        .child(Icon::new(IconName::ChevronRight).xsmall())
        .into_any_element()
}

/// Whether `line` goes on with `previous`, soon after and from the same author.
fn follows(previous: &Line, line: &Line) -> bool {
    let of = |line: &Line| match line {
        Line::Message { author, at, .. } => Some((*author, at.unwrap_or_else(Timestamp::now))),
        Line::Report { author, at, .. } | Line::Sprint { author, at, .. } => {
            Some((Some(*author), *at))
        }
        Line::Activity(_) => None,
    };
    match (of(previous), of(line)) {
        (Some((author, before)), Some((next, after))) => {
            author == next
                && day(previous) == day(line)
                && after.duration_since(before) < SignedDuration::from_mins(5)
        }
        (None, None) => true,
        _ => false,
    }
}

/// When a line was written, where the human is.
fn day(line: &Line) -> Date {
    let at = match line {
        Line::Message { at, .. } => at.unwrap_or_else(Timestamp::now),
        Line::Report { at, .. } | Line::Sprint { at, .. } => *at,
        Line::Activity(entries) => entries.last().map_or_else(Timestamp::now, |last| last.at),
    };
    at.to_zoned_datetime(TimeZone::system()).date()
}

fn today() -> Date {
    Timestamp::now()
        .to_zoned_datetime(TimeZone::system())
        .date()
}

fn day_separator(name: String, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    h_flex()
        .w_full()
        .pt_2()
        .pb_6()
        .justify_center()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.muted_foreground)
        .child(name)
}

fn author(id: Uuid, missions: &Missions) -> Author {
    let mut colleagues = missions.colleagues().iter();
    Author {
        name: labels::name(missions.colleague_name(id)).into(),
        rank: colleagues.position(|colleague| colleague.id == id),
    }
}

fn channel_name(place: Place, missions: &Entity<Missions>, cx: &App) -> String {
    match place {
        Place::General => tr!("general"),
        Place::Private { colleague, .. } => {
            let name = missions.read(cx).colleague_name(colleague);
            labels::name(name)
        }
    }
}

/// Says why nobody replies for now.
fn notice_line(text: String, is_leave: bool, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let icon = match is_leave {
        true => Icon::default().path("icons/tree-palm.svg"),
        false => Icon::new(IconName::Pause),
    };
    h_flex()
        .debug_selector(|| "notice".into())
        .px_4()
        .py_2()
        .gap_3()
        .rounded(px(16.0))
        .bg(theme.muted)
        .text_sm()
        .text_color(theme.muted_foreground)
        .child(icon.small().flex_none())
        .child(div().flex_1().min_w_0().child(text))
}

/// Says that the budget of the month is almost spent, or is spent.
fn budget_line(text: String, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    h_flex()
        .debug_selector(|| "budget-notice".into())
        .px_4()
        .py_2()
        .gap_3()
        .rounded(px(16.0))
        .bg(theme.muted)
        .text_sm()
        .text_color(theme.warning)
        .child(Icon::new(IconName::TriangleAlert).small().flex_none())
        .child(div().flex_1().min_w_0().child(text))
}

fn muted(text: String, cx: &App) -> impl IntoElement + use<> {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

#[cfg(test)]
mod tests {
    use client::Demo;
    use gpui::TestAppContext;

    use super::*;

    #[gpui::test]
    fn only_new_messages_come_in(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let api: Arc<dyn Api> = Arc::new(Demo::new());
        let live = cx.new(|_| Live::silent());
        let missions = cx.new(|cx| Missions::new(Arc::clone(&api), &live, cx));
        let (screen, cx) = cx.add_window_view(|window, cx| {
            ChannelScreen::new(api, &live, missions, Place::General, window, cx)
        });
        cx.run_until_parked();
        let known = screen.read_with(cx, |screen, _| {
            assert!(screen.arrivals.iter().all(Option::is_none));
            assert_eq!(screen.arrivals.len(), screen.lines.len());
            screen.lines.len()
        });

        let thread = screen.read_with(cx, |screen, _| screen.thread.clone());
        thread.update(cx, |thread, cx| thread.say("Du nouveau ?".into(), cx));
        cx.run_until_parked();
        screen.read_with(cx, |screen, _| {
            assert!(screen.lines.len() > known);
            assert_eq!(screen.arrivals.len(), screen.lines.len());
            let (old, new) = screen.arrivals.split_at(known);
            assert!(old.iter().all(Option::is_none) && new.iter().all(Option::is_some));
        });
    }

    #[test]
    fn messages_that_follow_each_other_are_grouped() {
        let line = |author, minutes: i64| Line::Message {
            author,
            // Around noon, so that these are on the same day almost everywhere.
            at: Some(Timestamp::from_second(1_800_014_400 + minutes * 60).unwrap()),
            text: String::new(),
        };
        let ada = Some(Uuid::nil());
        assert!(follows(&line(ada, 0), &line(ada, 4)));
        assert!(!follows(&line(ada, 0), &line(ada, 6)));
        assert!(!follows(&line(ada, 0), &line(None, 1)));
    }
}
