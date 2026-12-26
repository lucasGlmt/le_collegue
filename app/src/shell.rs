use std::sync::Arc;

use client::{Api, Error, VERSION, is_outdated};
use gpui::{
    App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Subscription, Task, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::spinner::Spinner;
use gpui_component::{ActiveTheme, h_flex, v_flex};

use crate::app_view::{AppView, SignOut};
use crate::components::{toast_release, toast_warning, top_bar};
use crate::i18n::{APP_NAME, tr};
use crate::labels;
use crate::login_form::LoginForm;
use crate::state::releases::{Releases, releases};
use crate::state::{Connect, Credentials, Live, ask, forget, load, save};

/// Where the API to use comes from.
pub enum Start {
    /// The keychain, or the human if there is nothing there.
    Saved,
    /// The settings of a developer. They are not saved.
    Settings(Credentials),
    /// Already known: the demo.
    Ready(Arc<dyn Api>),
}

/// The whole window: it connects to the API, then shows the app.
pub struct Shell {
    connect: Connect,
    stage: Stage,
    /// Whether signing out has something to remove from the keychain.
    is_saved: bool,
    /// What is being waited for. The previous one stops when replaced.
    task: Task<()>,
    /// Listens to new versions of the app.
    releases: Option<Subscription>,
}

enum Stage {
    Connecting,
    /// The API may answer later: what is saved is kept.
    Failed(Error, Credentials),
    Login(Entity<LoginForm>),
    Open(Entity<AppView>),
}

impl Shell {
    pub fn new(
        start: Start,
        connect: Connect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            connect,
            stage: Stage::Connecting,
            is_saved: false,
            task: Task::ready(()),
            releases: None,
        };
        match start {
            Start::Saved => this.read_saved(window, cx),
            Start::Settings(credentials) => this.check(credentials, window, cx),
            Start::Ready(api) => this.open(api, tr!("demo"), window, cx),
        }
        this
    }

    fn read_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = load(cx);
        self.task = cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            // Fails if the window was closed.
            let _ = this.update_in(cx, |this, window, cx| match saved {
                Ok(Some(credentials)) => {
                    this.is_saved = true;
                    this.check(credentials, window, cx);
                }
                Ok(None) => this.ask("", None, window, cx),
                Err(()) => this.ask("", Some(tr!("keychain-unreadable")), window, cx),
            });
        });
    }

    /// Opens the app if the API accepts these credentials.
    fn check(&mut self, credentials: Credentials, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = Stage::Connecting;
        cx.notify();
        let connect = self.connect.clone();
        let connected = cx.background_spawn(async move {
            let api = connect(&credentials);
            (api, credentials)
        });
        self.task = cx.spawn_in(window, async move |this, cx| {
            let (api, credentials) = connected.await;
            let _ = this.update_in(cx, |this, window, cx| match api {
                Ok(api) => this.open(api, credentials.address, window, cx),
                // These ones will never work.
                Err(error @ (Error::Unauthorized | Error::InvalidAddress(_))) => {
                    let address = &credentials.address;
                    let reason = labels::connection(&error, address);
                    this.ask(address, Some(reason), window, cx);
                }
                Err(error) => {
                    this.stage = Stage::Failed(error, credentials);
                    cx.notify();
                }
            });
        });
    }

    fn ask(
        &mut self,
        address: &str,
        reason: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let connect = self.connect.clone();
        let form = cx.new(|cx| LoginForm::new(connect, address, reason, window, cx));
        cx.subscribe_in(&form, window, |this, _, connected, window, cx| {
            this.keep(&connected.credentials, window, cx);
            let address = connected.credentials.address.clone();
            this.open(Arc::clone(&connected.api), address, window, cx);
        })
        .detach();
        self.stage = Stage::Login(form);
        cx.notify();
    }

    /// Saves what works for the next time.
    fn keep(&mut self, credentials: &Credentials, window: &mut Window, cx: &mut Context<Self>) {
        let saved = save(credentials, cx);
        self.task = cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            let _ = this.update_in(cx, |this, window, cx| match saved {
                Ok(()) => this.is_saved = true,
                Err(()) => toast_warning(tr!("keychain-unwritable"), window, cx),
            });
        });
    }

    fn open(
        &mut self,
        api: Arc<dyn Api>,
        server: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let version = ask(&api, cx, |api| api.version());
        let live = cx.new(|cx| Live::new(Arc::clone(&api), cx));
        let app = cx.new(|cx| AppView::new(api, live, server, window, cx));
        // Not the task of this view, which may still be saving the credentials.
        cx.spawn_in(window, async move |this, cx| {
            // Otherwise the app tells itself that nothing works.
            let Ok(version) = version.await else {
                return;
            };
            // Fails if the window was closed.
            let _ = this.update_in(cx, |this, window, cx| {
                if is_outdated(&version) {
                    let text = tr!("server-outdated", server = version.as_str(), app = VERSION);
                    toast_warning(text, window, cx);
                }
                this.follow_releases(version, window, cx);
            });
        })
        .detach();
        cx.subscribe_in(&app, window, |this, _, _: &SignOut, window, cx| {
            this.sign_out(window, cx);
        })
        .detach();
        self.stage = Stage::Open(app);
        cx.notify();
    }

    /// Tells the human about new versions of the app, that use a server of this version.
    fn follow_releases(&mut self, server: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(releases) = releases(cx) else {
            return;
        };
        let tell = move |releases: Entity<Releases>, window: &mut Window, cx: &mut App| {
            if let Some(release) = releases.update(cx, |releases, _| releases.take_news()) {
                toast_release(&release, &server, window, cx);
            }
        };
        tell(releases.clone(), window, cx);
        self.releases = Some(
            cx.observe_in(&releases, window, move |_, releases, window, cx| {
                tell(releases, window, cx);
            }),
        );
    }

    fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask("", None, window, cx);
        if !self.is_saved {
            return;
        }
        let forgotten = forget(cx);
        self.task = cx.spawn_in(window, async move |this, cx| {
            let forgotten = forgotten.await;
            let _ = this.update_in(cx, |this, window, cx| match forgotten {
                Ok(()) => this.is_saved = false,
                Err(()) => toast_warning(tr!("keychain-kept"), window, cx),
            });
        });
    }

    fn failure(
        error: &Error,
        credentials: &Credentials,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let retried = credentials.clone();
        let address = credentials.address.clone();
        v_flex()
            .items_center()
            .gap_5()
            .child(
                div()
                    .max_w(px(420.0))
                    .text_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(labels::connection(error, &address)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("change-server")
                            .debug_selector(|| "change-server".into())
                            .label(tr!("change-server"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.ask(&address, None, window, cx);
                            })),
                    )
                    .child(
                        Button::new("retry")
                            .debug_selector(|| "retry".into())
                            .primary()
                            .label(tr!("retry"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.check(retried.clone(), window, cx);
                            })),
                    ),
            )
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let splash = |below| {
            v_flex()
                .items_center()
                .gap_5()
                .child(
                    div()
                        .text_3xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(APP_NAME),
                )
                .child(below)
                .into_any_element()
        };
        let content = match &self.stage {
            Stage::Open(app) => return app.clone().into_any_element(),
            Stage::Connecting => splash(Spinner::new().into_any_element()),
            Stage::Failed(error, credentials) => {
                splash(Self::failure(error, credentials, cx).into_any_element())
            }
            Stage::Login(form) => form.clone().into_any_element(),
        };
        let theme = cx.theme();
        v_flex()
            .size_full()
            .text_size(theme.font_size)
            .bg(theme.background)
            .text_color(theme.foreground)
            // To move the window.
            .child(top_bar(div().into_any_element(), cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    // As high as the bar, to be in the middle of the window.
                    .pb(crate::components::TOP_BAR_HEIGHT)
                    .child(content),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use client::Demo;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use gpui_component::Root;

    use super::*;

    const TOKEN: &str = "the-right-token";

    /// What the fake server answers, and the addresses it was asked at.
    struct Server {
        is_down: bool,
        asked: Vec<String>,
    }

    /// The keychain of tests is always empty.
    fn start(
        start: Start,
        cx: &mut TestAppContext,
    ) -> (Arc<Mutex<Server>>, Entity<Shell>, &mut VisualTestContext) {
        start_with(start, false, cx)
    }

    fn start_with(
        start: Start,
        is_down: bool,
        cx: &mut TestAppContext,
    ) -> (Arc<Mutex<Server>>, Entity<Shell>, &mut VisualTestContext) {
        cx.update(gpui_component::init);
        let server = Arc::new(Mutex::new(Server {
            is_down,
            asked: Vec::new(),
        }));
        let asked = Arc::clone(&server);
        let connect: Connect = Arc::new(move |credentials| {
            let mut server = asked.lock().unwrap();
            server.asked.push(credentials.address.clone());
            if server.is_down {
                return Err(Error::Unreachable("down".into()));
            }
            if credentials.token != TOKEN {
                return Err(Error::Unauthorized);
            }
            Ok(Arc::new(Demo::new()))
        });
        let mut shell = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| Shell::new(start, connect, window, cx));
            shell = Some(view.clone());
            Root::new(view, window, cx)
        });
        (server, shell.unwrap(), cx)
    }

    fn click(cx: &mut VisualTestContext, name: &'static str) {
        let bounds = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked();
    }

    fn settings(token: &str) -> Start {
        Start::Settings(Credentials::typed("collegue.example.com", token))
    }

    #[gpui::test]
    fn credentials_are_asked_until_they_work(cx: &mut TestAppContext) {
        let (server, _, cx) = start(Start::Saved, cx);
        cx.run_until_parked();
        cx.simulate_input("collegue.example.com");
        click(cx, "connect");
        // The key is missing.
        assert!(server.lock().unwrap().asked.is_empty());

        click(cx, "token");
        cx.simulate_input("wrong");
        click(cx, "connect");
        assert!(cx.debug_bounds("connect").is_some());
        cx.simulate_keystrokes("backspace backspace backspace backspace backspace");
        cx.simulate_input(TOKEN);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("connect").is_none());
        assert!(cx.debug_bounds("general").is_some());
        let expected = ["https://collegue.example.com"; 2];
        assert_eq!(server.lock().unwrap().asked, expected);
    }

    #[gpui::test]
    fn new_versions_are_offered_once(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let version = "999.0.0".into();
            let latest = move || {
                let version = String::clone(&version);
                Ok(client::Release { version })
            };
            crate::state::releases::init(Arc::new(latest), None, cx);
        });
        let (_, _, cx) = start(settings(TOKEN), cx);
        cx.run_until_parked();
        assert!(cx.debug_bounds("see-release").is_some());
        click(cx, "see-release");
        let expected = "https://github.com/lucasGlmt/le_collegue/releases/tag/v999.0.0";
        assert_eq!(cx.opened_url().as_deref(), Some(expected));

        // The settings still show it, unless the human does not want to know.
        click(cx, "administration");
        click(cx, "tab-settings");
        assert!(cx.debug_bounds("open-release").is_some());
        click(cx, "look-for-releases");
        assert!(cx.debug_bounds("open-release").is_none());
    }

    #[gpui::test]
    fn known_credentials_open_the_app(cx: &mut TestAppContext) {
        let (_, shell, cx) = start(settings(TOKEN), cx);
        shell.read_with(cx, |shell, _| assert!(!shell.is_saved));
        assert!(cx.debug_bounds("general").is_some());

        click(cx, "administration");
        click(cx, "sign-out");
        click(cx, "cancel");
        assert!(cx.debug_bounds("general").is_some());
        click(cx, "sign-out");
        click(cx, "confirm");
        assert!(cx.debug_bounds("general").is_none());
        assert!(cx.debug_bounds("connect").is_some());
    }

    #[gpui::test]
    fn refused_credentials_are_asked_again(cx: &mut TestAppContext) {
        let (server, _, cx) = start(settings("outdated"), cx);
        cx.run_until_parked();
        // The address is still there: only the key has to be typed.
        cx.simulate_input(TOKEN);
        click(cx, "connect");
        assert!(cx.debug_bounds("general").is_some());
        assert_eq!(server.lock().unwrap().asked.len(), 2);
    }

    #[gpui::test]
    fn server_that_does_not_answer_is_tried_again(cx: &mut TestAppContext) {
        let (server, _, cx) = start_with(settings(TOKEN), true, cx);
        // Nothing has to be typed again.
        assert!(cx.debug_bounds("connect").is_none());
        click(cx, "retry");
        assert!(cx.debug_bounds("retry").is_some());
        server.lock().unwrap().is_down = false;
        click(cx, "retry");
        assert!(cx.debug_bounds("general").is_some());
    }
}
