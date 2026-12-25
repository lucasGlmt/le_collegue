use std::sync::Arc;

use client::Api;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    KeyBinding, ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Window,
    actions, div, px,
};
use gpui_component::dialog::DialogId;
use gpui_component::input::{
    Enter, IndentInline, InputEvent, MoveDown, MoveUp, Textarea, TextareaState,
};
use gpui_component::{ActiveTheme, Icon, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName;
use protocol::{Colleague, mentions};

use crate::components::{Reference, Typing, presence};
use crate::i18n::tr;
use crate::labels;
use crate::route::Route;
use crate::state::{Missions, Place, Projects, is_over};
use crate::theme::{self, scaled};

actions!(palette, [TogglePalette]);

/// What opens and closes it.
pub const SHORTCUT: &str = if cfg!(target_os = "macos") {
    "cmd-p"
} else {
    "ctrl-p"
};

pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(SHORTCUT, TogglePalette, None)]);
}

/// What the human asks for. The palette is then closed.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Go(Route),
    Say(Place, String),
    AddMission,
    AddColleague,
}

/// A line to choose.
#[derive(Debug, Clone, PartialEq)]
enum Choice {
    /// Writes the whole name in the text.
    Complete(Reference, String),
    Run(Command, String),
}

/// A text field over the current screen, to write to a colleague or go somewhere without
/// the mouse.
pub struct Palette {
    missions: Entity<Missions>,
    projects: Entity<Projects>,
    text: Entity<TextareaState>,
    selected: usize,
    scroll: ScrollHandle,
    /// `None` once it is closed.
    dialog: Option<DialogId>,
}

impl EventEmitter<Command> for Palette {}

impl Palette {
    pub fn open(
        api: Arc<dyn Api>,
        missions: Entity<Missions>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let palette = cx.new(|cx| Self::new(api, missions, window, cx));
        let content = palette.clone();
        let dialog = window.open_dialog(cx, move |dialog, _, _| {
            let closed = content.downgrade();
            dialog
                .w(px(620.0))
                .margin_top(px(96.0))
                .p_0()
                .close_button(false)
                .on_ok(|_, _, _| false)
                .on_close(move |_, _, cx| {
                    // Fails if nothing holds it anymore.
                    let _ = closed.update(cx, |this, _| this.dialog = None);
                })
                .child(content.clone())
        });
        palette.update(cx, |this, cx| {
            this.dialog = Some(dialog);
            this.text.update(cx, |text, cx| text.focus(window, cx));
        });
        palette
    }

    fn new(
        api: Arc<dyn Api>,
        missions: Entity<Missions>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .placeholder(tr!("palette-example"))
        });
        cx.subscribe(&text, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.selected = 0;
                this.scroll.scroll_to_item(0);
                cx.notify();
            }
        })
        .detach();
        // The cursor may have moved.
        cx.observe(&text, |_, _, cx| cx.notify()).detach();
        cx.observe(&missions, |_, _, cx| cx.notify()).detach();
        let projects = cx.new(|_| Projects::new(api));
        projects.update(cx, |projects, cx| projects.refresh(cx));
        cx.observe(&projects, |_, _, cx| cx.notify()).detach();
        Self {
            missions,
            projects,
            text,
            selected: 0,
            scroll: ScrollHandle::new(),
            dialog: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.dialog.take() {
            window.close_dialog_by_id(dialog, cx);
        }
    }

    fn typing(&self, cx: &App) -> Option<Typing> {
        let text = self.text.read(cx);
        Typing::find(&text.value(), text.cursor())
    }

    fn choices(&self, cx: &App) -> Vec<Choice> {
        let missions = self.missions.read(cx);
        if let Some(typing) = self.typing(cx) {
            let names = match typing.reference {
                Reference::Colleague => {
                    typing.suggest(missions.colleagues().iter().map(|it| it.name.as_str()))
                }
                Reference::Project => {
                    let names = self.projects.read(cx).names().iter();
                    typing.suggest(names.map(String::as_str))
                }
            };
            if !names.is_empty() {
                let complete = |name| Choice::Complete(typing.reference, name);
                return names.into_iter().map(complete).collect();
            }
        }
        let text = self.text.read(cx).value();
        let text = text.trim();
        if is_message(text) {
            let addressed = address(text, missions.colleagues());
            let send = addressed.map(|(place, text)| {
                let label = match place {
                    Place::General => tr!("send-general"),
                    Place::Private { colleague, .. } => {
                        tr!(
                            "send-to",
                            name = labels::name(missions.colleague_name(colleague))
                        )
                    }
                };
                Choice::Run(Command::Say(place, text), label)
            });
            return send.into_iter().collect();
        }
        commands(missions)
            .into_iter()
            .filter(|(_, label)| is_found(text, label))
            .map(|(command, label)| Choice::Run(command, label))
            .collect()
    }

    fn select(&mut self, is_next: bool, cx: &mut Context<Self>) {
        let count = self.choices(cx).len();
        if count > 0 {
            let step = if is_next { 1 } else { count - 1 };
            self.selected = (self.selected.min(count - 1) + step) % count;
            self.scroll.scroll_to_item(self.selected);
            cx.notify();
        }
        // The cursor stays where it is.
        cx.stop_propagation();
    }

    fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.choices(cx).into_iter().nth(index) {
            Some(Choice::Complete(reference, name)) => {
                let Some(typing) = self.typing(cx) else {
                    return;
                };
                self.text.update(cx, |text, cx| {
                    let rest = &text.value()[typing.range.end..];
                    let space = match rest.starts_with(char::is_whitespace) {
                        true => "",
                        false => " ",
                    };
                    let name = format!("{}{name}{space}", reference.sign());
                    text.set_selected_range(typing.range, cx);
                    text.replace(name, window, cx);
                    text.focus(window, cx);
                });
                self.selected = 0;
                cx.notify();
            }
            Some(Choice::Run(command, _)) => {
                self.close(window, cx);
                cx.emit(command);
            }
            None => {}
        }
    }

    fn row(&self, index: usize, choice: &Choice, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let icon = |name| Icon::new(name).small().text_color(muted).into_any_element();
        let (icon, label): (AnyElement, _) = match choice {
            Choice::Complete(Reference::Colleague, name) => (icon(IconName::CircleUser), name),
            Choice::Complete(Reference::Project, name) => (icon(IconName::FolderKanban), name),
            Choice::Run(command, label) => {
                let icon = match command {
                    Command::Go(Route::Channel(Place::Private { colleague, .. })) => {
                        let missions = self.missions.read(cx);
                        let known = missions.colleague(*colleague);
                        let is_busy = missions.busy(*colleague).is_some();
                        known.map_or_else(
                            || icon(IconName::CircleUser),
                            |it| presence(&it.conversation, is_busy, cx).into_any_element(),
                        )
                    }
                    Command::Go(Route::Requests) => icon(IconName::Hand),
                    Command::Go(Route::Workspace) => icon(IconName::HardDrive),
                    Command::Go(Route::Administration) => icon(IconName::Settings),
                    Command::Go(Route::Channel(_) | Route::Conversation { .. }) => {
                        icon(IconName::MessageSquare)
                    }
                    Command::Go(Route::Missions | Route::Mission(_)) => icon(IconName::ListTodo),
                    Command::Say(..) => icon(IconName::ArrowUp),
                    Command::AddMission | Command::AddColleague => icon(IconName::Plus),
                };
                (icon, label)
            }
        };
        let hover = theme.list_hover;
        let row = h_flex()
            .id(("palette", index))
            .debug_selector(move || format!("palette-{index}"))
            .h(scaled(36.0))
            .flex_none()
            .px_2()
            .gap_2()
            .rounded_md()
            .cursor_pointer()
            .child(h_flex().flex_none().w_5().justify_center().child(icon))
            .child(div().flex_1().min_w_0().truncate().child(label.clone()))
            .on_click(cx.listener(move |this, _, window, cx| this.choose(index, window, cx)));
        match index == self.selected {
            true => row.bg(theme.sidebar_accent),
            false => row.hover(move |style| style.bg(hover)),
        }
    }
}

/// Everything that can be done without writing to anyone.
fn commands(missions: &Missions) -> Vec<(Command, String)> {
    let go = |route, label| (Command::Go(route), label);
    let mut commands = vec![go(Route::Channel(Place::General), tr!("general"))];
    let colleagues = missions.colleagues().iter();
    commands.extend(colleagues.map(|it| go(Route::Channel(Place::private(it)), it.name.clone())));
    commands.push(go(Route::Requests, tr!("human-requests")));
    commands.push(go(Route::Workspace, tr!("workspace")));
    commands.push(go(Route::Missions, tr!("missions")));
    commands.push(go(Route::Administration, tr!("administration")));
    if !missions.colleagues().is_empty() {
        commands.push((Command::AddMission, tr!("new-mission")));
    }
    commands.push((Command::AddColleague, tr!("new-colleague")));
    let ongoing = missions.sorted().unwrap_or_default().into_iter();
    commands.extend(ongoing.filter(|mission| !is_over(mission)).map(|mission| {
        go(
            Route::Mission(mission.id),
            labels::mission(&mission.objective),
        )
    }));
    commands
}

/// Whether a label has all these words, or their beginning, whatever the accents.
fn is_found(text: &str, label: &str) -> bool {
    let label = simple(label);
    let mut words = label.split(|letter: char| !letter.is_alphanumeric());
    let mut has = |start: &str| words.any(|word| word.starts_with(start));
    let text = simple(text);
    let searched = text.split(|letter: char| !letter.is_alphanumeric());
    // In the same order.
    searched.filter(|word| !word.is_empty()).all(&mut has)
}

fn simple(text: &str) -> String {
    let letters = text.to_lowercase();
    letters
        .chars()
        .map(|letter| match letter {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// Whether the human writes to someone, rather than looking for something.
fn is_message(text: &str) -> bool {
    let mut words = text.split_whitespace();
    words.any(|word| {
        word.trim_start_matches(['(', '«', '"', '\''])
            .starts_with('@')
    })
}

/// Where a message goes, and what is said there: to a colleague alone if it begins with its
/// name, otherwise in the channel that those it names all read. `None` if it can't be sent.
fn address(text: &str, colleagues: &[Colleague]) -> Option<(Place, String)> {
    let first = colleagues
        .iter()
        .filter_map(|it| Some((it, strip_name(text, &it.name)?)))
        // Of Ada and Ada Lovelace, the latter.
        .min_by_key(|(_, rest)| rest.len());
    let is_named = |text: &str| colleagues.iter().any(|it| mentions(text, &it.name));
    match first {
        Some((colleague, rest)) if !is_named(rest) => {
            let rest = rest.trim_start_matches([',', ':']).trim();
            (!rest.is_empty()).then(|| (Place::private(colleague), rest.to_owned()))
        }
        _ => is_named(text).then(|| (Place::General, text.to_owned())),
    }
}

/// What follows a name at the beginning of a message.
fn strip_name<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = text.strip_prefix('@')?.chars();
    for letter in name.trim().chars() {
        if !rest.next()?.to_lowercase().eq(letter.to_lowercase()) {
            return None;
        }
    }
    let rest = rest.as_str();
    let is_whole = !rest.starts_with(char::is_alphanumeric);
    is_whole.then(|| rest.trim_start())
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let choices = self.choices(cx);
        self.selected = self.selected.min(choices.len().saturating_sub(1));
        let rows: Vec<_> = choices
            .iter()
            .enumerate()
            .map(|(index, choice)| self.row(index, choice, cx))
            .collect();
        let text = self.text.read(cx).value();
        let empty = choices.is_empty().then(|| match is_message(&text) {
            true => tr!("palette-incomplete"),
            false => tr!("palette-nothing"),
        });
        let theme = cx.theme();
        v_flex()
            .text_size(theme.font_size)
            .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
                if !enter.shift {
                    cx.stop_propagation();
                    this.choose(this.selected, window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                cx.stop_propagation();
                // It only writes: nothing leaves without Enter.
                let selected = this.choices(cx).into_iter().nth(this.selected);
                if matches!(selected, Some(Choice::Complete(..))) {
                    this.choose(this.selected, window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.select(false, cx)))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.select(true, cx)))
            .child(
                div()
                    .debug_selector(|| "palette".into())
                    .p_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(Textarea::new(&self.text).appearance(false)),
            )
            .child(
                v_flex()
                    .id("palette-choices")
                    .p_2()
                    .max_h(px(340.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows)
                    .children(empty.map(|text| {
                        div()
                            .px_2()
                            .py_1()
                            .text_color(theme.muted_foreground)
                            .child(text)
                    })),
            )
            .child(
                div()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .bg(theme::field(cx))
                    .rounded_b_lg()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!("palette-help")),
            )
    }
}

#[cfg(test)]
mod tests {
    use client::Demo;

    use super::*;

    #[test]
    fn messages_go_to_those_they_name() {
        let demo = Demo::empty();
        for name in ["Ada", "Ada Lovelace", "Zoé"] {
            demo.create_colleague(name, "", None).unwrap();
        }
        let known = demo.colleagues().unwrap();
        let sent = |text: &str| address(text, &known);
        let private = |index: usize, text: &str| {
            let colleague: &Colleague = &known[index];
            Some((Place::private(colleague), text.to_owned()))
        };
        assert_eq!(sent("@Ada vois /Bilan"), private(0, "vois /Bilan"));
        assert_eq!(sent("@ada, tu es là ?"), private(0, "tu es là ?"));
        assert_eq!(sent("@Ada Lovelace: vois"), private(1, "vois"));
        assert_eq!(sent("@ZOÉ vois"), private(2, "vois"));
        for text in ["@Zoé vois avec @Ada", "Bonjour @Zoé"] {
            assert_eq!(sent(text), Some((Place::General, text.to_owned())));
        }
        for text in ["@Ada", "@Zoé ,", "@Adam vois", "@Bob vois", "vois"] {
            assert_eq!(sent(text), None, "{text}");
        }
    }

    #[test]
    fn commands_are_found_by_the_beginning_of_words() {
        for text in ["", "gen", "GÉNÉRAL", " gen "] {
            assert!(is_found(text, "Général"), "{text}");
        }
        assert!(is_found("nou mis", "Nouvelle mission"));
        assert!(is_found("mission", "Nouvelle mission"));
        assert!(!is_found("ission", "Nouvelle mission"));
        assert!(!is_found("nouvelle x", "Nouvelle mission"));
    }
}
