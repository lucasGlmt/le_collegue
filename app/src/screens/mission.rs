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
use crate::state::{Live, Missions, OpenMission, Place, is_over};

/// A mission, where the human replies to its agent.
pub struct MissionScreen {
    state: Entity<OpenMission>,
    /// Knows the colleagues.
    missions: Entity<Missions>,
    /// Whether the colleagues to choose from are shown.
    is_choosing: bool,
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
        cx.observe(&missions, |_, _, cx| cx.notify()).detach();
        Self {
            state,
            missions,
            is_choosing: false,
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

        let title = match self.back {
            // Its objective is not something that the human wrote.
            Route::Channel(Place::Private { colleague, .. }) => {
                let name = self.missions.read(cx).colleague_name(colleague);
                labels::conversation(name.unwrap_or("ce collègue"))
            }
            _ => mission.objective.clone(),
        };

        v_flex()
            .gap_2()
            .child(div().text_2xl().child(title))
            .child(
                h_flex()
                    .gap_3()
                    .child(status_tag(mission.status))
                    .children(labels::state(mission))
                    .children(command),
            )
            .children(self.colleague(mission, cx))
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
            let label = match (self.is_choosing, mission.colleague_id) {
                (true, _) => "Annuler",
                (false, Some(_)) => "Changer",
                (false, None) => "Confier à…",
            };
            Button::new("change-colleague")
                .debug_selector(|| "change-colleague".into())
                .label(label)
                .disabled(is_acting)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.is_choosing = !this.is_choosing;
                    cx.notify();
                }))
        });

        let choices = (self.is_choosing && !is_over(mission)).then(|| {
            let choice = |name: String, label: String, colleague: Option<Uuid>| {
                let selector = name.clone();
                Button::new(gpui::SharedString::from(name))
                    .debug_selector(move || selector)
                    .label(label)
                    .disabled(is_acting)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.is_choosing = false;
                        this.state
                            .update(cx, |state, cx| state.assign(colleague, cx));
                        cx.notify();
                    }))
            };
            let others = colleagues
                .iter()
                .enumerate()
                .filter(|(_, colleague)| Some(colleague.id) != mission.colleague_id)
                .map(|(index, colleague)| {
                    let name = format!("assign-{index}");
                    choice(name, colleague.name.clone(), Some(colleague.id))
                });
            let nobody = mission
                .colleague_id
                .map(|_| choice("unassign".into(), "Personne pour l'instant".into(), None).ghost());
            h_flex()
                .flex_wrap()
                .gap_2()
                .children(others)
                .children(nobody)
        });

        Some(
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .gap_3()
                        .child(labels::colleague(mission, name))
                        .children(change),
                )
                .children(choices),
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
