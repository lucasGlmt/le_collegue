use gpui::{
    AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme, h_flex, v_flex};
use protocol::Colleague;

use crate::labels;
use crate::state::Missions;

/// The title of the list of colleagues, with a button to add one.
pub struct NewColleague {
    missions: Entity<Missions>,
    name: Entity<InputState>,
    is_open: bool,
    is_creating: bool,
    error: Option<String>,
}

/// Emitted once a colleague exists.
pub struct Created(pub Colleague);

impl EventEmitter<Created> for NewColleague {}

impl NewColleague {
    pub fn new(missions: Entity<Missions>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Son nom, puis Entrée"));
        cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.create(window, cx),
            InputEvent::Change => {
                this.error = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        Self {
            missions,
            name,
            is_open: false,
            is_creating: false,
            error: None,
        }
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_open = !self.is_open;
        self.error = None;
        if self.is_open {
            self.name.update(cx, |name, cx| name.focus(window, cx));
        }
        cx.notify();
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() || self.is_creating {
            return;
        }
        // `@Name` would mean both.
        if self.missions.read(cx).is_name_taken(&name) {
            self.error = Some(labels::name_taken(&name));
            cx.notify();
            return;
        }

        self.is_creating = true;
        let created = self
            .missions
            .update(cx, |missions, cx| missions.create_colleague(name, cx));
        cx.spawn_in(window, async move |this, cx| {
            let created = created.await;
            // Fails if the window was closed.
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_creating = false;
                match created {
                    Ok(colleague) => {
                        this.is_open = false;
                        this.name
                            .update(cx, |name, cx| name.set_value("", window, cx));
                        cx.emit(Created(colleague));
                    }
                    Err(error) => this.error = Some(labels::error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for NewColleague {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let highlight = theme.sidebar_accent;
        let field = self.is_open.then(|| Input::new(&self.name));
        let error = self.error.clone().map(|error| {
            div()
                .px_2()
                .text_xs()
                .text_color(theme.warning)
                .child(error)
        });

        v_flex()
            .flex_none()
            .pt_3()
            .gap_1()
            .child(
                h_flex()
                    .pl_2()
                    .justify_between()
                    .text_color(theme.muted_foreground)
                    .child(div().text_xs().child("Collègues"))
                    .child(
                        div()
                            .id("add-colleague")
                            .debug_selector(|| "add-colleague".into())
                            .px_2()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(move |style| style.bg(highlight))
                            .on_click(cx.listener(|this, _, window, cx| this.toggle(window, cx)))
                            .child(if self.is_open { "×" } else { "+" }),
                    ),
            )
            .children(field)
            .children(error)
    }
}
