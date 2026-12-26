use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Task, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use jiff::Timestamp;
use protocol::{Action, Mission, State};
use uuid::Uuid;

use crate::components::{
    command_notice, error_alert, is_command, request_fields, toast, toast_error, top_bar,
};
use crate::i18n::tr;
use crate::route::{Navigate, Route};
use crate::state::{Change, Missions, Place, find, pending_request};
use crate::{computer, labels, site, theme as colors};

/// Everything that waits for the human, whoever asks and wherever.
pub struct RequestsScreen {
    missions: Entity<Missions>,
    /// Oldest first. Each one keeps what is being written there.
    cards: Vec<Entity<RequestCard>>,
}

impl EventEmitter<Navigate> for RequestsScreen {}

impl RequestsScreen {
    pub fn new(missions: Entity<Missions>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_in(&missions, window, |this, _, window, cx| {
            this.update_cards(window, cx);
            cx.notify();
        })
        .detach();
        let mut this = Self {
            missions,
            cards: Vec::new(),
        };
        this.update_cards(window, cx);
        this
    }

    /// Drops what was settled, maybe elsewhere, and adds what is new.
    fn update_cards(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = self.missions.read(cx).all_waiting();
        let waiting: Vec<_> = (waiting.into_iter())
            .filter_map(|mission| Some((mission.id, pending_request(mission)?)))
            .collect();
        self.cards
            .retain(|card| waiting.contains(&card.read(cx).key()));
        for (id, request) in waiting {
            if self
                .cards
                .iter()
                .any(|it| it.read(cx).key() == (id, request))
            {
                continue;
            }
            let missions = self.missions.clone();
            let card = cx.new(|cx| RequestCard::new(missions, id, request, window, cx));
            cx.observe(&card, |this, _, cx| {
                this.sort(cx);
                cx.notify();
            })
            .detach();
            cx.subscribe(&card, |_, _, Navigate(route), cx| cx.emit(Navigate(*route)))
                .detach();
            self.cards.push(card);
        }
        self.sort(cx);
    }

    fn sort(&mut self, cx: &App) {
        // Those whose time is not known yet are the last ones, in the order in which they came.
        self.cards.sort_by_key(|card| {
            let since = card.read(cx).since;
            (since.is_none(), since)
        });
    }
}

impl Render for RequestsScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let missions = self.missions.read(cx);
        let is_known = missions.sorted().is_some();
        let message = match (is_known, missions.error()) {
            (true, _) if self.cards.is_empty() => Some(tr!("no-request")),
            (false, None) => Some(tr!("loading")),
            _ => None,
        };
        v_flex()
            .size_full()
            .child(top_bar(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("human-requests"))
                    .into_any_element(),
                cx,
            ))
            .child(
                div().flex_1().min_h_0().child(
                    v_flex()
                        .size_full()
                        .p_6()
                        .gap_4()
                        .children(missions.error().map(error_alert))
                        .children(message)
                        .children(self.cards.iter().cloned())
                        .overflow_y_scrollbar(),
                ),
            )
    }
}

/// A question, or something to approve.
struct RequestCard {
    missions: Entity<Missions>,
    /// The mission, or the conversation, which waits.
    id: Uuid,
    /// Identifies what it asks, not to reply to something else.
    request: usize,
    /// When it asked. Known a little later.
    since: Option<Timestamp>,
    /// The answer to a question, or why something is denied.
    reply: Entity<InputState>,
    is_acting: bool,
    /// Stops when dropped.
    _asked: Task<()>,
}

impl EventEmitter<Navigate> for RequestCard {}

impl RequestCard {
    fn new(
        missions: Entity<Missions>,
        id: Uuid,
        request: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_question = find(missions.read(cx), id)
            .is_some_and(|mission| matches!(mission.state, State::AwaitingAnswer { .. }));
        let placeholder = match is_question {
            true => tr!("your-answer"),
            false => tr!("deny-reason"),
        };
        let reply = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        cx.observe(&reply, |_, _, cx| cx.notify()).detach();
        let since = missions.read(cx).asked_at(id, request, cx);
        let asked = cx.spawn(async move |this, cx| {
            // It only serves to sort them, and to tell how long ago this was.
            if let Ok(since) = since.await {
                let _ = this.update(cx, |this, cx| {
                    this.since = since;
                    cx.notify();
                });
            }
        });
        Self {
            missions,
            id,
            request,
            since: None,
            reply,
            is_acting: false,
            _asked: asked,
        }
    }

    fn key(&self) -> (Uuid, usize) {
        (self.id, self.request)
    }

    fn settle(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_acting {
            return;
        }
        self.is_acting = true;
        cx.notify();
        let done = labels::changed(&change, None);
        let settled = self
            .missions
            .update(cx, |missions, cx| missions.change(self.id, change, cx));
        let this = cx.weak_entity();
        // The card goes away before this ends.
        window
            .spawn(cx, async move |cx| {
                let settled = settled.await;
                // Fails if the window was closed.
                let _ = cx.update(|window, cx| {
                    match settled {
                        Ok(()) => toast(done, window, cx),
                        Err(error) => toast_error(&error, window, cx),
                    }
                    let _ = this.update(cx, |this, cx| {
                        this.is_acting = false;
                        cx.notify();
                    });
                });
            })
            .detach();
    }

    fn button(
        &self,
        name: &'static str,
        label: String,
        change: Change,
        cx: &Context<Self>,
    ) -> Button {
        let id = self.id;
        Button::new(name)
            .debug_selector(move || format!("{name}-{id}"))
            .label(label)
            .rounded_full()
            .disabled(self.is_acting)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.settle(change.clone(), window, cx);
            }))
    }

    /// Who asks, since when, and for which work.
    fn origin(&self, mission: &Mission, cx: &Context<Self>) -> impl IntoElement + use<> {
        let missions = self.missions.read(cx);
        let colleague = mission.colleague_id.and_then(|id| missions.colleague(id));
        let conversation = colleague.filter(|it| it.conversation.id == mission.id);
        let (work, route) = match conversation {
            Some(colleague) => (
                tr!("conversation", name = colleague.name.as_str()),
                Route::Channel(Place::private(colleague)),
            ),
            None => (
                labels::mission(&mission.objective),
                Route::Mission(mission.id),
            ),
        };
        let id = self.id;
        let muted = cx.theme().muted_foreground;
        h_flex()
            .gap_3()
            .justify_between()
            .text_sm()
            .text_color(muted)
            .child(
                div()
                    .id("origin")
                    .debug_selector(move || format!("origin-{id}"))
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .hover(|style| style.underline())
                    .child(work)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Navigate(route)))),
            )
            .children(
                self.since
                    .map(|at| div().flex_none().child(labels::when(at))),
            )
    }
}

impl Render for RequestCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = v_flex()
            .flex_none()
            .w_full()
            .max_w(px(760.0))
            .p_5()
            .gap_3()
            .rounded(px(24.0))
            .bg(colors::request(cx));
        let missions = self.missions.read(cx);
        // It is about to go away otherwise.
        let mission = find(missions, self.id);
        let Some(mission) = mission.filter(|it| pending_request(it) == Some(self.request)) else {
            return card;
        };
        let request = self.request;
        let reply = self.reply.read(cx).value().trim().to_owned();
        let colleague = mission.colleague_id;
        let name = colleague.and_then(|id| missions.colleague_name(id));
        let (title, fields, buttons) = match &mission.state {
            State::AwaitingApproval { skill, input, .. } => {
                let (title, fields) =
                    labels::approval(name, skill, input, |id| missions.objective(id));
                let approve = Change::Act(vec![Action::Approve { request }]);
                let reason = if reply.is_empty() {
                    tr!("denied")
                } else {
                    reply
                };
                let deny = Change::Act(vec![Action::Deny { request, reason }]);
                let trust = site::requested(skill, input).map(|site| {
                    let label = tr!("trust", site = site.as_str());
                    self.button("trust", label, Change::Trust { site, request }, cx)
                });
                let approve = self.button("approve", tr!("approve"), approve, cx);
                let is_refused = computer::is_refused(skill, cx);
                let approve = approve.when(is_refused, |button| button.disabled(true));
                let mut buttons = vec![approve.primary()];
                buttons.extend(trust);
                buttons.push(self.button("deny", tr!("deny"), deny, cx).ghost());
                (title, fields, buttons)
            }
            State::AwaitingAnswer { question, .. } => {
                let is_empty = reply.is_empty();
                let answer = Change::Act(vec![Action::Answer {
                    request,
                    answer: reply,
                }]);
                let answer = self.button("answer", tr!("answer"), answer, cx).primary();
                let title = tr!("question", name = labels::name(name));
                let answer = answer.when(is_empty, |button| button.disabled(true));
                (title, labels::unnamed(question), vec![answer])
            }
            _ => return card,
        };
        let id = self.id;
        card.child(self.origin(mission, cx))
            .child(div().font_weight(FontWeight::MEDIUM).child(title))
            .child(
                div()
                    .id("input")
                    // A command must be read whole.
                    .when(!is_command(mission), |it| it.max_h(px(260.0)))
                    .overflow_y_scroll()
                    .child(request_fields(fields, cx)),
            )
            .child(
                div()
                    .debug_selector(move || format!("reply-{id}"))
                    .child(Input::new(&self.reply).small()),
            )
            .children(command_notice(mission, cx))
            .child(h_flex().flex_wrap().gap_2().children(buttons))
    }
}
