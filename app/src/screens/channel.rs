use std::sync::Arc;

use client::Api;
use gpui::{
    Anchor, AnyElement, App, AppContext, Context, Entity, EventEmitter, InteractiveElement,
    IntoElement, ListAlignment, ParentElement, Render, SharedString, StatefulInteractiveElement,
    StyleRefinement, Styled, WeakEntity, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_component::{ActiveTheme, Disableable, IconName, Sizable, h_flex, v_flex};
use protocol::{Action, Mission, MissionStatus, State};
use uuid::Uuid;

use crate::colleague_form::ColleagueForm;
use crate::components::{
    confirm, error_alert, message, raw_text, toast, toast_error, toast_warning,
};
use crate::labels;
use crate::route::{Navigate, Route};
use crate::state::{Line, Live, Missions, Notice, Place, Thread, Unsent};

/// A channel, where the human writes to one or all colleagues.
pub struct ChannelScreen {
    thread: Entity<Thread>,
    /// Knows the names of colleagues.
    missions: Entity<Missions>,
    draft: Entity<TextareaState>,
    scroller: Entity<MessageScrollerState>,
    /// Those that `scroller` knows.
    lines: Vec<Line>,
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
        let thread = cx.new(|cx| Thread::new(api, live, place, cx));
        cx.observe_in(&thread, window, |this, _, window, cx| {
            this.show_lines(cx);
            this.mark_read(window, cx);
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| this.mark_read(window, cx))
            .detach();
        cx.subscribe_in(&thread, window, |this, _, Unsent(text), window, cx| {
            this.draft.update(cx, |draft, cx| {
                // Something else may have been written meanwhile.
                let text = format!("{text}\n{}", draft.value());
                draft.set_value(text.trim_end().to_owned(), window, cx);
            });
        })
        .detach();
        cx.subscribe_in(&thread, window, |_, _, notice, window, cx| match notice {
            Notice::Failed(error) => toast_error(error, window, cx),
            Notice::Unheard => toast_warning(labels::UNHEARD, window, cx),
        })
        .detach();
        cx.observe(&missions, |_, _, cx| cx.notify()).detach();

        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder(labels::WRITE)
        });
        cx.subscribe_in(&draft, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        })
        .detach();

        let scroller =
            cx.new(|cx| MessageScrollerState::new(0, cx).with_alignment(ListAlignment::Bottom));
        cx.observe(&scroller, |_, _, cx| cx.notify()).detach();
        Self {
            thread,
            missions,
            draft,
            scroller,
            lines: Vec::new(),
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

    /// Must be called when another screen replaces this one.
    pub fn leave(&mut self) {
        self.is_shown = false;
    }

    /// Asks to confirm, as this can't be undone.
    fn confirm_deletion(&self, colleague: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let missions = self.missions.read(cx);
        let name = missions.colleague_name(colleague);
        let title = format!("Supprimer {} ?", name.unwrap_or("ce collègue"));
        let text = labels::deletion(missions.count_ongoing(colleague));
        let this = cx.weak_entity();
        let delete = move |window: &mut Window, cx: &mut App| {
            // Fails if the colleague was deleted elsewhere.
            let _ = this.update(cx, |this, cx| this.delete(colleague, window, cx));
        };
        confirm(title, text, "Supprimer", delete, window, cx);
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
                Ok(()) => toast(
                    format!("{name} ne fait plus partie de tes collègues."),
                    window,
                    cx,
                ),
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
        if !replaced.is_empty() || count > 0 {
            self.scroller.update(cx, |scroller, cx| {
                scroller.splice(replaced, count, cx);
            });
            self.lines = new;
        }
        cx.notify();
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.draft.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.draft
            .update(cx, |draft, cx| draft.set_value("", window, cx));
        self.thread.update(cx, |thread, cx| thread.say(text, cx));
        self.scroller
            .update(cx, |scroller, cx| scroller.scroll_to_end(cx));
    }

    fn header(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let thread = self.thread.read(cx);
        let place = thread.place();
        let details = match (place, thread.mission()) {
            (Place::General, _) => Some("Tous tes collègues, ou @Nom pour un seul".into()),
            (_, Some(mission)) if mission.status == MissionStatus::Paused => {
                Some(labels::status(mission.status).into())
            }
            (_, mission) => mission.and_then(labels::state),
        };
        let details = match self.is_deleting {
            true => Some("Suppression en cours…".into()),
            false => details,
        };
        let actions = self.actions(place, cx);

        h_flex()
            .flex_none()
            .px_6()
            .py_3()
            .gap_4()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .min_w_0()
                    .child(
                        div()
                            .text_lg()
                            .child(channel_name(place, &self.missions, cx)),
                    )
                    .children(details.map(|details: String| muted(details, cx))),
            )
            .children(actions)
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
                         label: &'static str,
                         run: fn(&mut Self, Place, Uuid, Uuid, &mut Window, &mut Context<Self>)| {
            let this = this.clone();
            PopupMenuItem::element(move |_, cx| {
                let entry = div().debug_selector(|| name.into()).child(label);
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
                .tooltip("Actions")
                .disabled(self.is_deleting)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    menu.item(item(
                        "configure",
                        "Configurer",
                        |this, _, id, _, window, cx| {
                            let colleague = this.missions.read(cx).colleague(id).cloned();
                            if colleague.is_some() {
                                ColleagueForm::open(this.missions.clone(), colleague, window, cx);
                            }
                        },
                    ))
                    .item(item(
                        "journal",
                        "Journal et notes",
                        |_, place, _, id, _, cx| {
                            cx.emit(Navigate(Route::Conversation { id, place }));
                        },
                    ))
                    .separator()
                    .item(item(
                        "delete",
                        "Supprimer…",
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
            let text = match thread.is_loaded() {
                true => "Aucun message pour l'instant.",
                // The error says enough.
                false if thread.error().is_some() => "",
                false => "Chargement…",
            };
            return div()
                .flex_1()
                .p_6()
                .child(muted(text.into(), cx))
                .into_any_element();
        }

        let this = cx.entity().downgrade();
        MessageScroller::new("messages", self.scroller.clone(), move |index, _, cx| {
            let line = this
                .upgrade()
                .and_then(|entity| entity.read(cx).line(index, &this, cx));
            div().w_full().px_6().py_1().children(line)
        })
        .with_row_style(StyleRefinement::default().pb(px(4.0)))
        .with_jump_button_label("Aller au dernier message")
        .flex_1()
        .min_h_0()
        .into_any_element()
    }

    fn line(&self, index: usize, this: &WeakEntity<Self>, cx: &App) -> Option<AnyElement> {
        let name = |id| -> SharedString {
            let name = self.missions.read(cx).colleague_name(id);
            name.unwrap_or("Collègue").to_owned().into()
        };
        Some(match self.lines.get(index)? {
            Line::Report {
                author,
                at,
                mission,
                objective,
                report,
            } => {
                let (this, mission) = (this.clone(), *mission);
                let open = Button::new(("mission", index))
                    .debug_selector(move || format!("report-{index}"))
                    .link()
                    .small()
                    .label(labels::mission(objective))
                    .on_click(move |_, _, cx| {
                        // Fails if the channel was closed.
                        let _ = this.update(cx, |_, cx| {
                            cx.emit(Navigate(Route::Mission(mission)));
                        });
                    });
                let text = labels::report(report);
                v_flex()
                    .items_start()
                    .child(message(
                        ("message", index).into(),
                        Some(name(*author)),
                        Some(*at),
                        &text,
                        cx,
                    ))
                    .child(open)
                    .into_any_element()
            }
            Line::Message { author, at, text } => {
                let author = author.map(name);
                message(("message", index).into(), author, *at, text, cx).into_any_element()
            }
            Line::Activity(entry) => {
                let title = labels::event(&entry.event).0;
                let time = labels::short_time(entry.at);
                muted(format!("{title} · {time}"), cx).into_any_element()
            }
        })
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
        let button = |name: &'static str, label, action: Action| {
            Button::new(name)
                .debug_selector(|| name.into())
                .label(label)
                .disabled(self.thread.read(cx).is_acting())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let action = action.clone();
                    this.thread.update(cx, |thread, cx| thread.act(action, cx));
                }))
        };
        let approve = Action::Approve { request };
        let deny = Action::Deny {
            request,
            reason: "refusé".into(),
        };

        Some(
            v_flex()
                .flex_none()
                .p_4()
                .gap_3()
                .border_1()
                .border_color(cx.theme().warning)
                .rounded_md()
                .child(labels::approval(skill))
                .child(
                    div()
                        .id(("request", request))
                        .max_h(px(220.0))
                        .overflow_y_scroll()
                        .child(raw_text(input.clone().into(), cx)),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(button("approve", "Approuver", approve).primary())
                        .child(button("deny", "Refuser", deny)),
                ),
        )
    }

    fn composer(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let is_empty = self.draft.read(cx).value().trim().is_empty();
        h_flex()
            .items_end()
            .gap_2()
            .child(
                div()
                    .debug_selector(|| "draft".into())
                    .flex_1()
                    .min_w_0()
                    .child(Textarea::new(&self.draft)),
            )
            .child(
                Button::new("send")
                    .debug_selector(|| "send".into())
                    .primary()
                    .label("Envoyer")
                    .disabled(is_empty)
                    .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
            )
    }
}

impl Render for ChannelScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let thread = self.thread.read(cx);
        let older = thread.has_older().then(|| {
            h_flex().flex_none().justify_center().pt_2().child(
                Button::new("older")
                    .ghost()
                    .label("Messages plus anciens")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.thread.update(cx, |thread, cx| thread.load_older(cx));
                    })),
            )
        });
        let is_paused = thread
            .mission()
            .is_some_and(|mission| mission.status == MissionStatus::Paused);
        let notice = is_paused.then_some(
            "En pause : tes messages seront lus à la reprise, depuis « Journal et notes » dans le menu.",
        );

        v_flex()
            .size_full()
            .child(self.header(cx))
            .children(older)
            .child(self.messages(cx))
            .child(
                v_flex()
                    .flex_none()
                    .px_6()
                    .pt_2()
                    .pb_4()
                    .gap_3()
                    .children(thread.error().map(error_alert))
                    .children(notice.map(|notice| muted(notice.into(), cx)))
                    .children(
                        thread
                            .mission()
                            .and_then(|mission| self.request(mission, cx)),
                    )
                    .child(self.composer(cx)),
            )
    }
}

fn channel_name(place: Place, missions: &Entity<Missions>, cx: &App) -> String {
    match place {
        Place::General => "Général".into(),
        Place::Private { colleague, .. } => {
            let name = missions.read(cx).colleague_name(colleague);
            name.unwrap_or("Collègue").into()
        }
    }
}

fn muted(text: String, cx: &App) -> impl IntoElement + use<> {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}
