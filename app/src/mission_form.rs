use std::rc::Rc;

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::dialog::DialogId;
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use gpui_component::{ActiveTheme, Disableable, Selectable, WindowExt, h_flex, v_flex};
use protocol::{Mission, MissionStatus};
use uuid::Uuid;

use crate::components::{Usual, model_menu, toast, toast_warning};
use crate::i18n::tr;
use crate::labels;
use crate::state::Missions;

/// A dialog to give a new mission to a colleague.
pub struct MissionForm {
    missions: Entity<Missions>,
    colleague: Option<Uuid>,
    objective: Entity<TextareaState>,
    /// The id of its own model. `None` for the one of the colleague.
    model: Option<String>,
    is_saving: bool,
    error: Option<String>,
    dialog: Option<DialogId>,
}

/// Emitted once a mission is created.
pub struct Created(pub Mission);

impl EventEmitter<Created> for MissionForm {}

impl MissionForm {
    pub fn open(missions: Entity<Missions>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let form = cx.new(|cx| Self::new(missions, window, cx));
        let content = form.clone();
        let dialog = window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(tr!("new-mission"))
                .w(px(560.0))
                // What is written would be lost by a click elsewhere.
                .overlay_closable(false)
                // The form closes it once saved.
                .on_ok(|_, _, _| false)
                .child(content.clone())
        });
        form.update(cx, |form, cx| {
            form.dialog = Some(dialog);
            let objective = &form.objective;
            objective.update(cx, |text, cx| text.focus(window, cx));
        });
        form
    }

    fn new(missions: Entity<Missions>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let objective = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 12)
                .placeholder(tr!("objective-example"))
        });
        cx.subscribe(&objective, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.error = None;
                cx.notify();
            }
        })
        .detach();
        // One may be deleted meanwhile.
        cx.observe(&missions, |_, _, cx| cx.notify()).detach();

        let colleague = missions.read(cx).colleagues().first().map(|c| c.id);
        Self {
            missions,
            colleague,
            objective,
            model: None,
            is_saving: false,
            error: None,
            dialog: None,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let objective = self.objective.read(cx).value().trim().to_owned();
        let Some(colleague) = self.colleague else {
            return;
        };
        if self.is_saving || objective.is_empty() {
            return;
        }
        self.is_saving = true;
        cx.notify();

        let model = self.model.clone();
        let created = self.missions.update(cx, |missions, cx| {
            missions.start_mission(colleague, objective, model, cx)
        });
        cx.spawn_in(window, async move |this, cx| {
            let created = created.await;
            // Fails if the dialog was closed: this is saved anyway.
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_saving = false;
                match created {
                    Ok(mission) => {
                        this.close(window, cx);
                        match mission.status {
                            MissionStatus::Draft | MissionStatus::Pending => {
                                toast_warning(tr!("mission-not-started"), window, cx);
                            }
                            _ => toast(tr!("mission-started"), window, cx),
                        }
                        cx.emit(Created(mission));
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

impl Render for MissionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let colleagues = self.missions.read(cx).colleagues().iter().enumerate();
        let choices: Vec<_> = colleagues
            .map(|(index, colleague)| {
                let id = colleague.id;
                Button::new(("choose", index))
                    .debug_selector(move || format!("choose-{index}"))
                    .label(colleague.name.clone())
                    .selected(self.colleague == Some(id))
                    .disabled(self.is_saving)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.colleague = Some(id);
                        cx.notify();
                    }))
            })
            .collect();
        let missions = self.missions.read(cx);
        let usual = self.colleague.and_then(|id| missions.colleague(id));
        let this = cx.weak_entity();
        let choose = Rc::new(move |model, _: &mut Window, cx: &mut App| {
            // Fails if the dialog was closed.
            let _ = this.update(cx, |this, cx| {
                this.model = model;
                this.error = None;
                cx.notify();
            });
        });
        let model = model_menu(
            "new-mission-model",
            self.model.as_deref(),
            Usual::Colleague(usual.and_then(|it| it.model.as_deref())),
            missions.models(),
            choose,
        );
        let model = model.map(|menu| {
            v_flex()
                .gap_1()
                .child(tr!("model"))
                .child(h_flex().child(menu))
        });
        let is_incomplete =
            self.colleague.is_none() || self.objective.read(cx).value().trim().is_empty();

        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .gap_2()
                    .child(tr!("colleague"))
                    .child(h_flex().flex_wrap().gap_2().children(choices)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(tr!("objective"))
                    .child(
                        div()
                            .debug_selector(|| "objective".into())
                            .child(Textarea::new(&self.objective).disabled(self.is_saving)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(tr!("objective-help")),
                    ),
            )
            .children(model)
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
                        Button::new("cancel-mission-form")
                            .debug_selector(|| "cancel-mission-form".into())
                            .label(tr!("cancel"))
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    )
                    .child(
                        Button::new("start-mission")
                            .debug_selector(|| "start-mission".into())
                            .primary()
                            .label(if self.is_saving {
                                tr!("starting")
                            } else {
                                tr!("start")
                            })
                            .disabled(self.is_saving || is_incomplete)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
