use std::rc::Rc;
use std::sync::Arc;

use client::Api;
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName;
use protocol::{Action, Mission, State};
use uuid::Uuid;

use crate::components::{
    Pace, Usual, command_notice, confirm, error_alert, journal, model_menu, notes, request_fields,
    sprint as steps, status_tag, toast, toast_error, top_bar,
};
use crate::i18n::tr;
use crate::route::{Navigate, Route};
use crate::state::{Change, Changed, Live, Missions, OpenMission, Place, is_over};
use crate::{computer, labels, site, theme as colors};

/// A mission, where the human replies to its agent.
pub struct MissionScreen {
    state: Entity<OpenMission>,
    /// Knows the colleagues.
    missions: Entity<Missions>,
    /// Where to go back.
    back: Route,
    /// The answer to a question, or why something is denied.
    reply: Entity<InputState>,
    /// The request for which `reply` is written.
    request: Option<usize>,
}

impl EventEmitter<Navigate> for MissionScreen {}

impl MissionScreen {
    pub fn new(
        api: Arc<dyn Api>,
        live: &Entity<Live>,
        missions: Entity<Missions>,
        id: Uuid,
        back: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| OpenMission::new(api, live, id, cx));
        cx.observe_in(&state, window, |this, state, window, cx| {
            // A reply must never be sent to another request.
            let request = state.read(cx).pending_request();
            if this.request != request {
                this.request = request;
                let placeholder = match state.read(cx).details().map(|d| &d.mission.state) {
                    Some(State::AwaitingApproval { .. }) => tr!("deny-reason"),
                    _ => tr!("your-answer"),
                };
                this.reply.update(cx, |reply, cx| {
                    reply.set_value("", window, cx);
                    reply.set_placeholder(placeholder, window, cx);
                });
            }
            cx.notify();
        })
        .detach();

        cx.subscribe_in(&state, window, |this, _, changed: &Changed, window, cx| {
            let Changed { change, result } = changed;
            let name = match change {
                Change::Assign(Some(id)) => this.missions.read(cx).colleague_name(*id),
                _ => None,
            };
            match result {
                Ok(()) => toast(labels::changed(change, name), window, cx),
                Err(error) => toast_error(error, window, cx),
            }
        })
        .detach();

        let reply = cx.new(|cx| InputState::new(window, cx));
        cx.observe(&reply, |_, _, cx| cx.notify()).detach();
        cx.observe(&missions, |_, _, cx| cx.notify()).detach();
        Self {
            state,
            missions,
            back,
            reply,
            request: None,
        }
    }

    /// A button that runs actions on the mission.
    fn button(
        &self,
        name: &'static str,
        label: impl Into<SharedString>,
        actions: Vec<Action>,
        cx: &Context<Self>,
    ) -> Button {
        self.change_button(name, label, Change::Act(actions), cx)
    }

    fn change_button(
        &self,
        name: &'static str,
        label: impl Into<SharedString>,
        change: Change,
        cx: &Context<Self>,
    ) -> Button {
        Button::new(name)
            .debug_selector(|| name.into())
            .label(label)
            .disabled(self.state.read(cx).is_acting())
            .on_click(cx.listener(move |this, _, _, cx| {
                let change = change.clone();
                this.state.update(cx, |state, cx| state.change(change, cx));
            }))
    }

    fn header(&self, mission: &Mission, cx: &Context<Self>) -> impl IntoElement + use<> {
        let command = labels::command(mission.status)
            .map(|(label, actions)| self.button("command", label, actions, cx));

        let title = match self.back {
            // Its objective is not something that the human wrote.
            Route::Channel(Place::Private { colleague, .. }) => {
                let name = self.missions.read(cx).colleague_name(colleague);
                tr!("conversation", name = labels::name(name))
            }
            _ => mission.objective.clone(),
        };

        v_flex()
            .gap_3()
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(status_tag(mission.status))
                    .children(labels::state(mission))
                    .children(command)
                    .children(self.cancel(mission, cx)),
            )
            .children(self.colleague(mission, cx))
            .children(self.model(mission, cx))
    }

    /// The model it relies on, and those it could. `None` once it is over.
    fn model(&self, mission: &Mission, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if is_over(mission) {
            return None;
        }
        let missions = self.missions.read(cx);
        let colleague = mission.colleague_id.and_then(|id| missions.colleague(id));
        let state = self.state.clone();
        let menu = model_menu(
            "mission-model",
            mission.model.as_deref(),
            Usual::Colleague(colleague.and_then(|it| it.model.as_deref())),
            missions.models(),
            Rc::new(move |model, _, cx| {
                state.update(cx, |state, cx| state.change(Change::Model(model), cx));
            }),
        )?;
        Some(h_flex().child(menu))
    }

    /// A button to give up the mission. `None` for a conversation, or once it is
    /// over.
    fn cancel(&self, mission: &Mission, cx: &Context<Self>) -> Option<Button> {
        if is_over(mission) || matches!(self.back, Route::Channel(_)) {
            return None;
        }
        let button = Button::new("cancel-mission")
            .debug_selector(|| "cancel-mission".into())
            .label(tr!("stop-ask"))
            .disabled(self.state.read(cx).is_acting())
            .on_click(cx.listener(|this, _, window, cx| {
                let state = this.state.clone();
                let cancel = move |_: &mut Window, cx: &mut App| {
                    let change = Change::Act(vec![Action::Cancel]);
                    state.update(cx, |state, cx| state.change(change, cx));
                };
                let title = tr!("stop-question");
                confirm(title, tr!("stop-help"), tr!("stop"), cancel, window, cx);
            }));
        Some(button)
    }

    /// Who is in charge of the mission, and who could be. `None` for a
    /// conversation.
    fn colleague(&self, mission: &Mission, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let missions = self.missions.read(cx);
        let colleagues = missions.colleagues();
        if colleagues.iter().any(|c| c.conversation.id == mission.id) {
            return None;
        }
        let is_acting = self.state.read(cx).is_acting();
        let name = mission
            .colleague_id
            .and_then(|id| missions.colleague_name(id));
        let change = (!is_over(mission)).then(|| {
            let label = match mission.colleague_id {
                Some(_) => tr!("assign-change"),
                None => tr!("assign-ask"),
            };
            Button::new("change-colleague")
                .debug_selector(|| "change-colleague".into())
                .label(label)
                .disabled(is_acting)
                .on_click(cx.listener(|this, _, window, cx| this.choose_colleague(window, cx)))
        });

        Some(
            h_flex()
                .gap_3()
                .child(labels::colleague(mission, name))
                .children(change),
        )
    }

    /// Opens a dialog to give the mission to someone else, or to nobody.
    fn choose_colleague(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(details) = self.state.read(cx).details() else {
            return;
        };
        let current = details.mission.colleague_id;
        let colleagues = self.missions.read(cx).colleagues().iter().enumerate();
        let mut choices: Vec<(SharedString, SharedString, Option<Uuid>)> = colleagues
            .filter(|(_, colleague)| Some(colleague.id) != current)
            .map(|(index, colleague)| {
                let name = format!("assign-{index}").into();
                (name, colleague.name.clone().into(), Some(colleague.id))
            })
            .collect();
        if current.is_some() {
            choices.push(("unassign".into(), tr!("assign-nobody").into(), None));
        }

        let state = self.state.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let buttons = choices.iter().cloned().map(|(name, label, colleague)| {
                let state = state.clone();
                let selector = name.to_string();
                let button = Button::new(name)
                    .debug_selector(move || selector)
                    .label(label)
                    .w_full()
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        state.update(cx, |state, cx| state.change(Change::Assign(colleague), cx));
                    });
                match colleague {
                    Some(_) => button,
                    None => button.ghost(),
                }
            });
            let help = tr!("assign-help");
            dialog.title(tr!("assign")).child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .pb_2()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(help),
                    )
                    .children(buttons),
            )
        });
    }

    /// What the agent asks to the human, if anything.
    fn request(&self, mission: &Mission, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let reply = self.reply.read(cx).value().trim().to_owned();
        let missions = self.missions.read(cx);
        let name = mission
            .colleague_id
            .and_then(|id| missions.colleague_name(id));
        let (title, fields, buttons) = match &mission.state {
            State::AwaitingApproval {
                request,
                skill,
                input,
            } => {
                let request = *request;
                let reason = if reply.is_empty() {
                    tr!("denied")
                } else {
                    reply
                };
                let approve = vec![Action::Approve { request }];
                let deny = vec![Action::Deny { request, reason }];
                let (title, fields) =
                    labels::approval(name, skill, input, |id| missions.objective(id));
                let approve = self.button("approve", tr!("approve"), approve, cx);
                let is_refused = computer::is_refused(skill, cx);
                let approve = if is_refused {
                    approve.disabled(true)
                } else {
                    approve
                };
                let mut buttons = vec![approve.primary()];
                if let Some(site) = site::requested(skill, input) {
                    let label = tr!("trust", site = site.as_str());
                    let trust = Change::Trust { site, request };
                    buttons.push(self.change_button("trust", label, trust, cx));
                }
                buttons.push(self.button("deny", tr!("deny"), deny, cx));
                (title, fields, buttons)
            }
            State::AwaitingAnswer { request, question } => {
                let is_empty = reply.is_empty();
                let answer = Action::Answer {
                    request: *request,
                    answer: reply,
                };
                let button = self
                    .button("answer", tr!("answer"), vec![answer], cx)
                    .primary();
                let button = if is_empty {
                    button.disabled(true)
                } else {
                    button
                };
                (
                    tr!("question", name = labels::name(name)),
                    labels::unnamed(question),
                    vec![button],
                )
            }
            _ => return None,
        };

        Some(
            v_flex()
                .p_4()
                .gap_3()
                .border_1()
                .border_color(cx.theme().warning)
                .rounded(px(10.0))
                .bg(colors::colleague_message(cx))
                .child(title)
                .child(request_fields(fields, cx))
                .children(command_notice(mission, cx))
                .child(
                    div()
                        .debug_selector(|| "reply".into())
                        .child(Input::new(&self.reply)),
                )
                .child(h_flex().flex_wrap().gap_2().children(buttons)),
        )
    }
}

impl Render for MissionScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let back = Button::new("back")
            .debug_selector(|| "back".into())
            .ghost()
            .icon(IconName::ArrowLeft)
            .tooltip(tr!("back"))
            .on_click(cx.listener(|this, _, _, cx| cx.emit(Navigate(this.back))));

        let place = match self.back {
            Route::Channel(_) => tr!("journal"),
            _ => tr!("mission"),
        };

        let is_conversation = matches!(self.back, Route::Channel(_));
        let state = self.state.read(cx);
        let error = state.error().map(error_alert);
        let is_loading = state.details().is_none() && error.is_none();
        let details = state.details().map(|details| {
            let older = (details.journal.len() < details.mission.journal_len).then(|| {
                h_flex().justify_center().child(
                    Button::new("older")
                        .debug_selector(|| "older".into())
                        .label(tr!("older-entries"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.update(cx, |state, cx| state.show_older(cx));
                        })),
                )
            });
            v_flex()
                .gap_6()
                .child(self.header(&details.mission, cx))
                .children(self.request(&details.mission, cx))
                .children(details.mission.sprint.as_ref().map(|sprint| {
                    steps(
                        "sprint".into(),
                        sprint,
                        Pace::of(Some(&details.mission)),
                        cx,
                    )
                }))
                // Those of a conversation have their own dialog.
                .children((!is_conversation && !details.notes.is_empty()).then(|| {
                    v_flex()
                        .gap_3()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(tr!("notes")))
                        .child(notes(&details.notes, cx))
                }))
                .children((!details.journal.is_empty()).then(|| {
                    v_flex()
                        .gap_3()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tr!("journal")),
                        )
                        .child(journal(&details.journal, cx))
                        .children(older)
                }))
        });

        v_flex()
            .size_full()
            .child(top_bar(
                h_flex()
                    .gap_2()
                    .child(back)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(place))
                    .into_any_element(),
                cx,
            ))
            .child(
                div().flex_1().min_h_0().child(
                    v_flex()
                        .size_full()
                        .p_6()
                        .gap_4()
                        .children(error)
                        .children(is_loading.then(|| tr!("loading")))
                        .children(details)
                        .overflow_y_scrollbar(),
                ),
            )
    }
}
