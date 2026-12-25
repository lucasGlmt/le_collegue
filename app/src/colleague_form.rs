use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::dialog::DialogId;
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::searchable_list::SearchableVec;
use gpui_component::select::{Select, SelectEvent, SelectState};
use gpui_component::{ActiveTheme, Disableable, IndexPath, WindowExt, h_flex, v_flex};
use jiff::civil::Time;
use protocol::{Colleague, MAX_INSTRUCTIONS};

use crate::components::{Usual, model_menu, toast};
use crate::i18n::tr;
use crate::labels;
use crate::state::Missions;

/// When a daily round can start, in hours.
const HOURS: std::ops::RangeInclusive<i8> = 6..=20;

/// A dialog to add a colleague, or to configure one.
pub struct ColleagueForm {
    missions: Entity<Missions>,
    /// The one to change, or `None` to add one.
    colleague: Option<Colleague>,
    name: Entity<InputState>,
    instructions: Entity<TextareaState>,
    /// When the colleague can make its daily round. `None` for never.
    times: Vec<Option<Time>>,
    round: Entity<SelectState<SearchableVec<String>>>,
    /// The id of the model that it usually relies on. `None` for the one of the server.
    model: Option<String>,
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

        let current = colleague.as_ref().and_then(|colleague| colleague.round);
        let times = times(current);
        let names: Vec<_> = times.iter().map(|time| labels::round(*time)).collect();
        let chosen = times.iter().position(|time| *time == current);
        let round = cx.new(|cx| {
            let chosen = chosen.map(|index| IndexPath::default().row(index));
            SelectState::new(SearchableVec::new(names), chosen, window, cx)
        });
        cx.subscribe(&round, |this, _, _: &SelectEvent<_>, cx| this.edited(cx))
            .detach();

        Self {
            missions,
            model: colleague.as_ref().and_then(|it| it.model.clone()),
            colleague,
            name,
            instructions,
            times,
            round,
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
        let chosen = self.round.read(cx).selected_index(cx);
        let round = chosen.and_then(|index| self.times.get(index.row).copied().flatten());
        let model = self.model.clone();
        let saved = self
            .missions
            .update(cx, |missions, cx| match &self.colleague {
                Some(colleague) => missions.configure(colleague, instructions, round, model, cx),
                None => missions.create_colleague(name, instructions, model, cx),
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
                            false => tr!("colleague-saved"),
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

/// The choices, with the current one even if the app does not offer it.
fn times(current: Option<Time>) -> Vec<Option<Time>> {
    let mut times: Vec<_> = HOURS
        .map(|hour| Some(Time::constant(hour, 0, 0, 0)))
        .collect();
    times.extend((!times.contains(&current)).then_some(current));
    times.push(None);
    times.sort_unstable();
    times.dedup();
    times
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
        let round = self.colleague.is_some().then(|| {
            v_flex()
                .gap_1()
                .child(tr!("round"))
                .child(
                    div()
                        .debug_selector(|| "round".into())
                        .child(Select::new(&self.round).disabled(self.is_saving)),
                )
                .child(div().text_sm().text_color(muted).child(tr!("round-help")))
        });
        let this = cx.weak_entity();
        let choose = Rc::new(move |model, _: &mut Window, cx: &mut App| {
            // Fails if the dialog was closed.
            let _ = this.update(cx, |this, cx| {
                this.model = model;
                this.edited(cx);
            });
        });
        let models = self.missions.read(cx).models();
        let model = model_menu(
            "colleague-model",
            self.model.as_deref(),
            Usual::Server,
            models,
            choose,
        );
        let model = model.map(|menu| {
            v_flex()
                .gap_1()
                .child(tr!("model"))
                .child(h_flex().child(menu))
                .child(div().text_sm().text_color(muted).child(tr!("model-help")))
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
            .children(model)
            .children(round)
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
