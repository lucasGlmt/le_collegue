use std::sync::Arc;

use client::Api;
use gpui::{
    AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Window, div,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{ActiveTheme, Disableable, h_flex, v_flex};
use protocol::{Action, Mission, State};
use uuid::Uuid;

use crate::components::{error_alert, journal, notes, raw_text, status_tag};
use crate::labels;
use crate::route::{Navigate, Route};
use crate::state::{Live, OpenMission};

/// A mission, where the human replies to its agent.
pub struct MissionScreen {
    state: Entity<OpenMission>,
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
                    Some(State::AwaitingApproval { .. }) => "Raison du refus (facultative)",
                    _ => "Ta réponse",
                };
                this.reply.update(cx, |reply, cx| {
                    reply.set_value("", window, cx);
                    reply.set_placeholder(placeholder, window, cx);
                });
            }
            cx.notify();
        })
        .detach();

        let reply = cx.new(|cx| InputState::new(window, cx));
        cx.observe(&reply, |_, _, cx| cx.notify()).detach();
        Self {
            state,
            back,
            reply,
            request: None,
        }
    }

    /// A button that runs actions on the mission.
    fn button(
        &self,
        name: &'static str,
        label: &'static str,
        actions: Vec<Action>,
        cx: &Context<Self>,
    ) -> Button {
        Button::new(name)
            .debug_selector(|| name.into())
            .label(label)
            .disabled(self.state.read(cx).is_acting())
            .on_click(cx.listener(move |this, _, _, cx| {
                let actions = actions.clone();
                this.state.update(cx, |state, cx| state.act(actions, cx));
            }))
    }

    fn header(&self, mission: &Mission, cx: &Context<Self>) -> impl IntoElement + use<> {
        let command = labels::command(mission.status)
            .map(|(label, actions)| self.button("command", label, actions, cx));

        v_flex()
            .gap_2()
            .child(div().text_2xl().child(mission.objective.clone()))
            .child(
                h_flex()
                    .gap_3()
                    .child(status_tag(mission.status))
                    .children(labels::state(mission))
                    .children(command),
            )
    }

    /// What the agent asks to the human, if anything.
    fn request(&self, mission: &Mission, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let reply = self.reply.read(cx).value().trim().to_owned();
        let (title, text, buttons) = match &mission.state {
            State::AwaitingApproval {
                request,
                skill,
                input,
            } => {
                let request = *request;
                let reason = if reply.is_empty() {
                    "refusé".into()
                } else {
                    reply
                };
                let approve = vec![Action::Approve { request }];
                let deny = vec![Action::Deny { request, reason }];
                (
                    labels::approval(skill),
                    input,
                    vec![
                        self.button("approve", "Approuver", approve, cx).primary(),
                        self.button("deny", "Refuser", deny, cx),
                    ],
                )
            }
            State::AwaitingAnswer { request, question } => {
                let is_empty = reply.is_empty();
                let answer = Action::Answer {
                    request: *request,
                    answer: reply,
                };
                let button = self
                    .button("answer", "Répondre", vec![answer], cx)
                    .primary();
                let button = if is_empty {
                    button.disabled(true)
                } else {
                    button
                };
                ("L'agent te demande :".into(), question, vec![button])
            }
            _ => return None,
        };

        Some(
            v_flex()
                .p_4()
                .gap_3()
                .border_1()
                .border_color(cx.theme().warning)
                .rounded_md()
                .child(title)
                .child(raw_text(text.clone().into(), cx))
                .child(
                    div()
                        .debug_selector(|| "reply".into())
                        .child(Input::new(&self.reply)),
                )
                .child(h_flex().gap_2().children(buttons)),
        )
    }
}

impl Render for MissionScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let back = Button::new("back")
            .debug_selector(|| "back".into())
            .ghost()
            .label("← Retour")
            .on_click(cx.listener(|this, _, _, cx| cx.emit(Navigate(this.back))));

        let state = self.state.read(cx);
        let error = state.error().map(error_alert);
        let is_loading = state.details().is_none() && error.is_none();
        let details = state.details().map(|details| {
            v_flex()
                .gap_6()
                .child(self.header(&details.mission, cx))
                .children(self.request(&details.mission, cx))
                .children((!details.notes.is_empty()).then(|| {
                    v_flex()
                        .gap_3()
                        .child(div().text_lg().child("Notes"))
                        .child(notes(&details.notes, cx))
                }))
                .children((!details.journal.is_empty()).then(|| {
                    v_flex()
                        .gap_3()
                        .child(div().text_lg().child("Journal"))
                        .child(journal(&details.journal, cx))
                }))
        });

        v_flex()
            .size_full()
            .p_6()
            .gap_4()
            .child(h_flex().child(back))
            .children(error)
            .children(is_loading.then_some("Chargement…"))
            .children(details)
            .overflow_y_scrollbar()
    }
}
