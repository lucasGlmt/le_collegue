use gpui::{
    AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Window, div, px,
};
use gpui_component::alert::Alert;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{Disableable, v_flex};

use crate::i18n::tr;
use crate::labels;
use crate::state::{Connect, Connected, Credentials};

/// Asks which API to use.
pub struct LoginForm {
    connect: Connect,
    address: Entity<InputState>,
    token: Entity<InputState>,
    is_connecting: bool,
    error: Option<String>,
}

impl EventEmitter<Connected> for LoginForm {}

impl LoginForm {
    /// `address` is the last one used, and `error` why it has to be asked again.
    pub fn new(
        connect: Connect,
        address: &str,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = |placeholder: String, window: &mut Window, cx: &mut Context<Self>| {
            let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change => {
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            })
            .detach();
            field
        };
        let server = field(tr!("server-address-example"), window, cx);
        let token = field(String::new(), window, cx);
        token.update(cx, |token, cx| token.set_masked(true, window, cx));
        // Only what is missing has to be typed.
        let first = if address.is_empty() {
            server.clone()
        } else {
            let address = address.to_owned();
            server.update(cx, |field, cx| field.set_value(address, window, cx));
            token.clone()
        };
        first.update(cx, |field, cx| field.focus(window, cx));
        Self {
            connect,
            address: server,
            token,
            is_connecting: false,
            error,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let credentials =
            Credentials::typed(&self.address.read(cx).value(), &self.token.read(cx).value());
        if self.is_connecting || credentials.address.is_empty() || credentials.token.is_empty() {
            return;
        }
        self.is_connecting = true;
        self.error = None;
        cx.notify();

        let connect = self.connect.clone();
        let connected = cx.background_spawn(async move {
            let api = connect(&credentials);
            (api, credentials)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (api, credentials) = connected.await;
            // Fails if the window was closed.
            let _ = this.update(cx, |this, cx| {
                this.is_connecting = false;
                match api {
                    Ok(api) => cx.emit(Connected { api, credentials }),
                    Err(error) => {
                        this.error = Some(labels::connection(&error, &credentials.address));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for LoginForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_empty = |field: &Entity<InputState>| field.read(cx).value().trim().is_empty();
        let is_incomplete = is_empty(&self.address) || is_empty(&self.token);

        v_flex()
            .w(px(400.0))
            .gap_5()
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("sign-in")),
            )
            .child(
                v_flex().gap_1().child(tr!("server-address")).child(
                    div()
                        .debug_selector(|| "address".into())
                        .child(Input::new(&self.address).disabled(self.is_connecting)),
                ),
            )
            .child(
                v_flex().gap_1().child(tr!("private-key")).child(
                    div().debug_selector(|| "token".into()).child(
                        Input::new(&self.token)
                            .mask_toggle()
                            .disabled(self.is_connecting),
                    ),
                ),
            )
            .children(
                self.error
                    .clone()
                    .map(|error| Alert::error("login-error", error)),
            )
            .child(
                Button::new("connect")
                    .debug_selector(|| "connect".into())
                    .primary()
                    .w_full()
                    .label(if self.is_connecting {
                        tr!("connecting")
                    } else {
                        tr!("sign-in-action")
                    })
                    .disabled(self.is_connecting || is_incomplete)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            )
    }
}
