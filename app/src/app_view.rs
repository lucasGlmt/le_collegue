use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use client::Api;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AnyView, App, AppContext, Context, Entity, EventEmitter, ExternalPaths, FontWeight,
    InputEvent, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, SystemNotification,
    Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{ActiveTheme, Icon, Sizable, TitleBar, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName;

use crate::colleague_form::{ColleagueForm, Created};
use crate::components::{FileOpener, TOP_BAR_HEIGHT, presence, toast_info};
use crate::file_viewer::{FileViewer, save_and_open};
use crate::i18n::{APP_NAME, tr};
use crate::mission_form::{self, MissionForm};
use crate::palette::{Command, Palette, TogglePalette};
use crate::route::{Navigate, Route};
use crate::screens::{
    AdministrationScreen, ChannelScreen, MissionScreen, MissionsScreen, RequestsScreen,
    WorkspaceScreen,
};
use crate::state::{Live, Missions, News, Place, Seen, find, is_previewable, last_message};
use crate::theme::scaled;
use crate::{computer, labels};

/// The frame around screens, which also decides which one is shown.
pub struct AppView {
    api: Arc<dyn Api>,
    /// The address of the API, to tell the human.
    server: SharedString,
    live: Entity<Live>,
    missions: Entity<Missions>,
    route: Route,
    screen: AnyView,
    /// Listens to the screen.
    _navigation: Subscription,
    /// `None` until something is known: what is already there at the start is no news.
    seen: Option<Seen>,
    /// Where each notification of the system leads, by its tag.
    notified: HashMap<SharedString, Route>,
    /// Those already opened, to keep what is being written there.
    channels: HashMap<Place, Entity<ChannelScreen>>,
    /// The latest one, maybe closed.
    palette: Option<Entity<Palette>>,
    /// Tells the server that commands can be run here. Stops when dropped.
    _presence: gpui::Task<()>,
}

/// Emitted when the human wants to use another API.
pub struct SignOut;

/// Emitted when the human chose another language.
pub struct LanguageChanged;

/// Identifies the notification about the budget.
const BUDGET: &str = "budget";
/// Longest text of a notification of the system, in characters.
const MAX_NOTIFICATION: usize = 200;

impl EventEmitter<SignOut> for AppView {}

impl AppView {
    pub fn new(
        api: Arc<dyn Api>,
        live: Entity<Live>,
        server: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let files = Arc::clone(&api);
        cx.set_global(FileOpener(Rc::new(
            move |path, window, cx| match is_previewable(path) {
                true => FileViewer::open(Arc::clone(&files), path, window, cx),
                false => save_and_open(&files, path, window, cx),
            },
        )));
        let missions = cx.new(|cx| Missions::new(Arc::clone(&api), &live, cx));
        cx.observe_in(&missions, window, |this, _, window, cx| {
            this.forget_deleted(window, cx);
            this.tell_news(window, cx);
            cx.notify();
        })
        .detach();

        let (this, handle) = (cx.weak_entity(), window.window_handle());
        cx.on_system_notification_response(move |response, cx| {
            // Fails if the window was closed.
            let _ = handle.update(cx, |_, window, cx| {
                this.update(cx, |this, cx| this.open_notified(&response.tag, window, cx))
            });
        });

        // Wherever the cursor is, unlike what the elements of this view listen to.
        let (this, handle) = (cx.weak_entity(), window.window_handle());
        App::on_action(cx, move |_: &TogglePalette, cx| {
            let this = this.clone();
            // The window is busy with the key.
            cx.defer(move |cx| {
                // Fails if the human signed out.
                let _ = handle.update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| this.toggle_palette(window, cx))
                });
            });
        });

        if let Some(permission) = computer::permission(cx) {
            cx.observe(&permission, |this, _, cx| {
                this._presence = computer::tell(&this.api, true, cx);
                // Some screens show what can be approved here.
                cx.refresh_windows();
            })
            .detach();
        }
        let presence = computer::tell(&api, false, cx);

        let general = cx.new(|cx| {
            let api = Arc::clone(&api);
            ChannelScreen::new(api, &live, missions.clone(), Place::General, window, cx)
        });
        general.update(cx, |general, cx| general.enter(window, cx));
        let (screen, navigation) = show(general.clone(), window, cx);
        Self {
            api,
            server: server.into(),
            live,
            missions,
            route: Route::Channel(Place::General),
            screen,
            _navigation: navigation,
            seen: None,
            notified: HashMap::new(),
            channels: HashMap::from([(Place::General, general)]),
            palette: None,
            _presence: presence,
        }
    }

    /// Closes the channels of colleagues that no longer exist.
    fn forget_deleted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let missions = self.missions.read(cx);
        // Nothing is known yet.
        if missions.sorted().is_none() {
            return;
        }
        let exists = |place: Place| match place {
            Place::General => true,
            Place::Private { colleague, .. } => missions.colleague_name(colleague).is_some(),
        };
        self.channels.retain(|place, _| exists(*place));
        let is_open = match self.route {
            Route::Channel(place) | Route::Conversation { place, .. } => exists(place),
            Route::Requests
            | Route::Missions
            | Route::Mission(_)
            | Route::Workspace
            | Route::Administration => true,
        };
        if !is_open {
            self.navigate(Route::Channel(Place::General), window, cx);
        }
    }

    /// Notifies the human of what is new, unless the app is in front.
    fn tell_news(&mut self, window: &Window, cx: &mut Context<Self>) {
        let missions = self.missions.read(cx);
        let Some(seen) = Seen::of(missions) else {
            return;
        };
        let Some(before) = self.seen.replace(seen.clone()) else {
            return;
        };
        // They were read, maybe elsewhere.
        let is_clear = |tag: &SharedString| match tag.as_ref() {
            BUDGET => seen.is_budget_clear(),
            _ => seen.is_clear(tag.parse().ok(), missions),
        };
        let read: Vec<_> = self
            .notified
            .keys()
            .filter(|tag| is_clear(tag))
            .cloned()
            .collect();
        let news = seen.since(&before, missions);
        for tag in read {
            self.notified.remove(&tag);
            cx.dismiss_system_notification(&tag).detach();
        }
        if window.is_window_active() {
            return;
        }
        for news in news {
            self.tell(news, cx);
        }
    }

    fn tell(&mut self, news: News, cx: &mut Context<Self>) {
        let missions = self.missions.read(cx);
        match news {
            News::Budget => {
                if let Some(alert) = missions.budget_alert() {
                    let text = labels::budget_alert(alert);
                    let title = tr!("budget-title");
                    self.notify(BUDGET.into(), title, &text, Route::Administration, cx);
                }
            }
            News::Message(place) => {
                let last = last_message(&self.api, place, missions, cx);
                cx.spawn(async move |this, cx| {
                    let Some((author, text)) = last.await else {
                        return;
                    };
                    // Fails if the app was closed.
                    let _ = this.update(cx, |this, cx| {
                        let name = labels::name(this.missions.read(cx).colleague_name(author));
                        let (tag, title) = match place {
                            Place::General => {
                                ("general".into(), tr!("notification-general", name = name))
                            }
                            Place::Private { colleague, .. } => (colleague.to_string(), name),
                        };
                        this.notify(tag, title, &text, Route::Channel(place), cx);
                    });
                })
                .detach();
            }
            News::Waiting(id) => {
                let Some(mission) = find(missions, id) else {
                    return;
                };
                let colleague = mission.colleague_id.and_then(|id| missions.colleague(id));
                let title = labels::name(colleague.map(|colleague| colleague.name.as_str()));
                let state = labels::state(mission).unwrap_or_default();
                let is_conversation = colleague.is_some_and(|it| it.conversation.id == id);
                let (text, route) = match colleague {
                    Some(colleague) if is_conversation => {
                        (state, Route::Channel(Place::private(colleague)))
                    }
                    _ => {
                        let mission = labels::mission(&mission.objective);
                        (format!("{mission}\n{state}"), Route::Mission(id))
                    }
                };
                // The same as its messages: a single notification for each colleague.
                let tag = mission.colleague_id.unwrap_or(id).to_string();
                self.notify(tag, title, &text, route, cx);
            }
        }
    }

    /// Shows a notification of the system, instead of the one with the same tag.
    fn notify(&mut self, tag: String, title: String, text: &str, route: Route, cx: &mut App) {
        let tag = SharedString::from(tag);
        // It is not drawn as in the app.
        let text = text.replace("**", "").replace('`', "");
        let mut body: String = text.trim().chars().take(MAX_NOTIFICATION).collect();
        if body.len() < text.trim().len() {
            body.push('…');
        }
        self.notified.insert(tag.clone(), route);
        cx.show_system_notification(SystemNotification {
            tag,
            title: title.into(),
            body: body.into(),
            actions: Vec::new(),
        });
    }

    /// Shows what a notification is about.
    fn open_notified(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        cx.activate(true);
        window.activate_window();
        // It may come from before the app was started again.
        if let Some(route) = self.notified.remove(tag) {
            self.navigate(route, window, cx);
        }
    }

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = self.palette.take()
            && palette.read(cx).is_open()
        {
            palette.update(cx, |palette, cx| palette.close(window, cx));
            return;
        }
        // Something else is being written there.
        if window.has_active_dialog(cx) {
            return;
        }
        let palette = Palette::open(Arc::clone(&self.api), self.missions.clone(), window, cx);
        cx.subscribe_in(&palette, window, |this, _, command, window, cx| {
            this.run(command.clone(), window, cx);
        })
        .detach();
        self.palette = Some(palette);
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::Go(route) => self.navigate(route, window, cx),
            Command::Say(place, text) => {
                // The human stays where they are. If this fails, the channel tells it and keeps
                // the text.
                let channel = self.channel(place, window, cx);
                channel.update(cx, |channel, cx| channel.say(text, cx));
                let sending = match place {
                    Place::General => tr!("sending-general"),
                    Place::Private { colleague, .. } => {
                        let name = self.missions.read(cx).colleague_name(colleague);
                        tr!("sending-to", name = labels::name(name))
                    }
                };
                toast_info(sending, window, cx);
            }
            Command::AddMission => {
                let form = MissionForm::open(self.missions.clone(), window, cx);
                cx.subscribe_in(&form, window, |this, _, created, window, cx| {
                    let mission_form::Created(mission) = created;
                    this.navigate(Route::Mission(mission.id), window, cx);
                })
                .detach();
            }
            Command::AddColleague => self.add_colleague(window, cx),
        }
    }

    /// The screen of a channel, which may not be the current one.
    fn channel(
        &mut self,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ChannelScreen> {
        let (api, missions) = (Arc::clone(&self.api), self.missions.clone());
        let screen = self.channels.entry(place).or_insert_with(|| {
            cx.new(|cx| ChannelScreen::new(api, &self.live, missions, place, window, cx))
        });
        screen.clone()
    }

    fn navigate(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        for channel in self.channels.values() {
            channel.update(cx, |channel, _| channel.leave());
        }
        let (screen, navigation) = self.open(route, window, cx);
        self.route = route;
        self.screen = screen;
        self._navigation = navigation;
        cx.notify();
    }

    /// The screen of a route. This is where new screens are added.
    fn open(
        &mut self,
        route: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyView, Subscription) {
        let api = Arc::clone(&self.api);
        let missions = self.missions.clone();
        let live = &self.live;
        let mission = |id, back, window: &mut Window, cx: &mut Context<Self>| {
            let screen = cx.new(|cx| {
                MissionScreen::new(
                    Arc::clone(&api),
                    live,
                    missions.clone(),
                    id,
                    back,
                    window,
                    cx,
                )
            });
            show(screen, window, cx)
        };
        match route {
            Route::Requests => {
                let screen = cx.new(|cx| RequestsScreen::new(missions, window, cx));
                show(screen, window, cx)
            }
            Route::Missions => show(cx.new(|cx| MissionsScreen::new(missions, cx)), window, cx),
            Route::Mission(id) => mission(id, Route::Missions, window, cx),
            Route::Conversation { id, place } => mission(id, Route::Channel(place), window, cx),
            Route::Workspace => {
                let screen = cx.new(|cx| WorkspaceScreen::new(api, live, missions, cx));
                show(screen, window, cx)
            }
            Route::Administration => {
                let server = self.server.clone();
                let screen =
                    cx.new(|cx| AdministrationScreen::new(api, live, missions, server, window, cx));
                cx.subscribe(&screen, |_, _, _: &SignOut, cx| cx.emit(SignOut))
                    .detach();
                cx.subscribe_in(
                    &screen,
                    window,
                    |this, _, _: &LanguageChanged, window, cx| {
                        for channel in this.channels.values() {
                            channel.update(cx, |channel, cx| channel.translate(window, cx));
                        }
                        cx.refresh_windows();
                    },
                )
                .detach();
                show(screen, window, cx)
            }
            Route::Channel(place) => {
                let screen = self.channel(place, window, cx);
                screen.update(cx, |screen, cx| screen.enter(window, cx));
                show(screen, window, cx)
            }
        }
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let missions = self.missions.read(cx);
        let general = self.link(
            "general",
            tr!("general"),
            Some(Icon::new(IconName::MessageSquare).into_any_element()),
            missions.general_unread(),
            Route::Channel(Place::General),
            cx,
        );
        let requests = self.link(
            "requests",
            tr!("human-requests"),
            Some(Icon::new(IconName::Hand).into_any_element()),
            missions.all_waiting().len(),
            Route::Requests,
            cx,
        );
        let colleagues: Vec<_> = missions
            .colleagues()
            .iter()
            .enumerate()
            .map(|(index, colleague)| {
                let name = format!("channel-{index}");
                let is_busy = missions.busy(colleague.id).is_some();
                self.link(
                    &name,
                    colleague.name.clone(),
                    Some(presence(&colleague.conversation, is_busy, cx).into_any_element()),
                    colleague.unread,
                    Route::Channel(Place::private(colleague)),
                    cx,
                )
            })
            .collect();
        let missions = self.link(
            "missions",
            tr!("missions"),
            Some(Icon::new(IconName::ListTodo).into_any_element()),
            // They are counted in the requests.
            0,
            Route::Missions,
            cx,
        );

        let workspace = self.link(
            "workspace",
            tr!("workspace"),
            Some(Icon::new(IconName::HardDrive).into_any_element()),
            0,
            Route::Workspace,
            cx,
        );
        let administration = self.link(
            "administration",
            tr!("administration"),
            Some(Icon::new(IconName::Settings).into_any_element()),
            0,
            Route::Administration,
            cx,
        );

        let theme = cx.theme();
        v_flex()
            .w(px(248.0))
            .h_full()
            .flex_none()
            .bg(theme.sidebar)
            .text_color(theme.sidebar_foreground)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(
                // Two bars must not share their state.
                div().id("sidebar-top").child(
                    TitleBar::new()
                        .window_controls(false)
                        .h(TOP_BAR_HEIGHT)
                        .bg(theme.sidebar)
                        .border_color(theme.sidebar)
                        .child(
                            div()
                                .pl_2()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.sidebar_accent_foreground)
                                .child(APP_NAME),
                        )
                        .child(
                            Button::new("open-palette")
                                .debug_selector(|| "open-palette".into())
                                .ghost()
                                .small()
                                .mr_2()
                                .icon(IconName::Search)
                                .tooltip_with_action(tr!("palette"), &TogglePalette, None)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_palette(window, cx);
                                })),
                        ),
                ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    v_flex()
                        .size_full()
                        .px_3()
                        .pt_1()
                        .gap(px(2.0))
                        .child(general)
                        .child(requests)
                        .child(workspace)
                        .child(missions)
                        .child(self.colleagues_title(cx))
                        .children(colleagues)
                        .overflow_y_scrollbar(),
                ),
            )
            .child(div().flex_none().px_3().py_2().child(administration))
    }

    /// The title of the list of colleagues, with a button to add one.
    fn colleagues_title(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        h_flex()
            .flex_none()
            .pt_5()
            .pb_1()
            .pl_2()
            .justify_between()
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("colleagues")),
            )
            .child(
                Button::new("add-colleague")
                    .debug_selector(|| "add-colleague".into())
                    .ghost()
                    .xsmall()
                    .icon(IconName::Plus)
                    .tooltip(tr!("add-colleague"))
                    .on_click(cx.listener(|this, _, window, cx| this.add_colleague(window, cx))),
            )
    }

    fn add_colleague(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = ColleagueForm::open(self.missions.clone(), None, window, cx);
        cx.subscribe_in(&form, window, |this, _, Created(colleague), window, cx| {
            this.navigate(Route::Channel(Place::private(colleague)), window, cx);
        })
        .detach();
    }

    /// A line of the sidebar, with how many things wait there for the human.
    fn link(
        &self,
        name: &str,
        label: String,
        icon: Option<AnyElement>,
        count: usize,
        route: Route,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let is_open = match self.route {
            Route::Conversation { place, .. } => route == Route::Channel(place),
            Route::Mission(_) => route == Route::Missions,
            current => route == current,
        };
        let highlight = theme.sidebar_accent;
        let strong = theme.sidebar_accent_foreground;
        let selector = name.to_owned();
        h_flex()
            .id(gpui::SharedString::from(name.to_owned()))
            .debug_selector(move || selector)
            .w_full()
            .h(scaled(34.0))
            .flex_none()
            .px_2()
            .gap_2()
            .text_sm()
            .rounded_md()
            .cursor_pointer()
            .hover(move |style| style.bg(highlight.opacity(0.6)))
            .on_click(cx.listener(move |this, _, window, cx| this.navigate(route, window, cx)))
            .when(is_open, |link| link.bg(highlight))
            .when(is_open || count > 0, |link| {
                link.text_color(strong).font_weight(FontWeight::MEDIUM)
            })
            .children(icon.map(|icon| h_flex().flex_none().w_5().justify_center().child(icon)))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .children((count > 0).then(|| {
                h_flex()
                    .flex_none()
                    .min_w_5()
                    .h_5()
                    .px(px(6.0))
                    .justify_center()
                    .rounded_full()
                    .bg(theme.primary)
                    .text_color(theme.primary_foreground)
                    .text_xs()
                    .child(count.to_string())
            }))
    }
}

fn show<S: Render + EventEmitter<Navigate>>(
    screen: Entity<S>,
    window: &mut Window,
    cx: &mut Context<AppView>,
) -> (AnyView, Subscription) {
    let navigation = cx.subscribe_in(&screen, window, |this, _, Navigate(route), window, cx| {
        this.navigate(*route, window, cx);
    });
    (screen.into(), navigation)
}

/// While the last thing used is the keyboard, nothing reacts to the mouse, and files dropped from
/// another program are ignored: dragging them only counts as a move of the mouse if it is sent
/// again.
fn wake_mouse(window: &mut Window, cx: &mut App) {
    if !window.last_input_was_keyboard() {
        return;
    }
    window.defer(cx, |window, cx| {
        let moved = MouseMoveEvent {
            position: window.mouse_position(),
            pressed_button: Some(MouseButton::Left),
            modifiers: window.modifiers(),
        };
        window.dispatch_event(moved.to_platform_input(), cx);
    });
}

impl Render for AppView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let font_size = cx.theme().font_size;
        h_flex()
            .size_full()
            .items_stretch()
            .text_size(font_size)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_drag_move::<ExternalPaths>(|_, window, cx| wake_mouse(window, cx))
            .child(self.sidebar(cx))
            .child(div().flex_1().min_w_0().h_full().child(self.screen.clone()))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use client::Demo;
    use gpui::{Modifiers, SystemNotificationResponse, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use protocol::{Action, Mission, State};

    use super::*;

    fn open_app(cx: &mut TestAppContext) -> (Arc<Demo>, Entity<AppView>, &mut VisualTestContext) {
        cx.update(gpui_component::init);
        cx.update(crate::palette::init);
        let demo = Arc::new(Demo::new());
        let api = Arc::clone(&demo);
        let live = cx.new(|_| Live::silent());
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let app = cx.new(|cx| AppView::new(api, live, "Démo", window, cx));
            view = Some(app.clone());
            Root::new(app, window, cx)
        });
        cx.run_until_parked();
        (demo, view.unwrap(), cx)
    }

    fn click(cx: &mut VisualTestContext, name: &'static str) {
        let bounds = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_request_is_approved_from_the_list(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        let mission = demo.missions().unwrap()[0].clone();
        assert!(matches!(mission.state, State::AwaitingApproval { .. }));

        click(cx, "missions");
        // Missions that wait for the human come first, the newest above.
        click(cx, "mission-1");
        let route = view.read_with(cx, |view, _| view.route);
        assert_eq!(route, Route::Mission(mission.id));

        click(cx, "approve");
        let updated = demo.mission(mission.id).unwrap();
        assert!(matches!(updated.state, State::Sleeping { .. }));
        assert!(cx.debug_bounds("approve").is_none());

        click(cx, "back");
        let route = view.read_with(cx, |view, _| view.route);
        assert_eq!(route, Route::Missions);
    }

    #[gpui::test]
    fn all_requests_are_settled_in_one_place(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        cx.simulate_resize(gpui::size(gpui::px(1300.0), gpui::px(1600.0)));
        let waiting = || {
            let conversations = demo.colleagues().unwrap().into_iter();
            let all = conversations.map(|it| it.conversation);
            all.chain(demo.missions().unwrap())
                .filter(crate::state::is_waiting)
                .collect::<Vec<_>>()
        };
        let all = waiting();
        assert!(all.len() > 2);
        let selector = |name: &str, id| -> &'static str { format!("{name}-{id}").leak() };
        click(cx, "requests");
        // The oldest one is above.
        let asked = |mission: &Mission| {
            let request = crate::state::pending_request(mission).unwrap();
            demo.journal(mission.id, request).unwrap().entries[0].at
        };
        let top =
            |cx: &mut VisualTestContext, id| cx.debug_bounds(selector("reply", id)).unwrap().top();
        let mut sorted = all.clone();
        sorted.sort_by_key(asked);
        let tops: Vec<_> = sorted.iter().map(|it| top(cx, it.id)).collect();
        assert!(tops.is_sorted(), "{tops:?}");

        for mission in &all {
            let id = mission.id;
            let is_question = matches!(mission.state, State::AwaitingAnswer { .. });
            click(cx, selector("reply", id));
            cx.simulate_input("Plutôt demain");
            click(
                cx,
                selector(if is_question { "answer" } else { "deny" }, id),
            );
            assert!(!waiting().iter().any(|it| it.id == id));
            // Only this one goes away.
            assert!(cx.debug_bounds(selector("reply", id)).is_none());
            let journal = demo.journal(id, mission.journal_len).unwrap().entries;
            let reply = format!("{:?}", journal[0].event);
            assert!(reply.contains("Plutôt demain"), "{reply}");
        }
        assert!(waiting().is_empty());
        let route = view.read_with(cx, |view, _| view.route);
        assert_eq!(route, Route::Requests);
    }

    #[gpui::test]
    fn a_request_leads_to_its_work(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        cx.simulate_resize(gpui::size(gpui::px(1300.0), gpui::px(1600.0)));
        let mission = demo.missions().unwrap()[0].clone();
        click(cx, "requests");
        let approve = |id| -> &'static str { format!("approve-{id}").leak() };
        assert!(cx.debug_bounds(approve(mission.id)).is_some());
        // Settled elsewhere, such as from Telegram.
        let request = crate::state::pending_request(&mission).unwrap();
        demo.act(mission.id, &Action::Approve { request }).unwrap();
        view.update(cx, |view, cx| {
            let id = mission.id;
            let update = protocol::Update::Mission { id };
            view.live.update(cx, |_, cx| cx.emit(update));
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds(approve(mission.id)).is_none());

        let ada = demo.colleagues().unwrap()[0].clone();
        click(cx, format!("origin-{}", ada.conversation.id).leak());
        let route = view.read_with(cx, |view, _| view.route);
        assert_eq!(route, Route::Channel(Place::private(&ada)));
    }

    #[gpui::test]
    fn a_question_needs_an_answer(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        let id = demo.missions().unwrap()[1].id;
        click(cx, "missions");
        click(cx, "mission-0");

        click(cx, "answer");
        let state = demo.mission(id).unwrap().state;
        assert!(matches!(state, State::AwaitingAnswer { .. }));

        click(cx, "reply");
        cx.simulate_input("Oui");
        click(cx, "answer");
        let state = demo.mission(id).unwrap().state;
        assert!(matches!(state, State::Sleeping { .. }));
    }

    #[gpui::test]
    fn everyone_is_written_to_from_the_first_screen(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        let before = demo.general().unwrap().len();
        // The field is ready to type.
        cx.simulate_input("@Zoé, tu es là ?");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let messages = demo.general().unwrap();
        assert_eq!(messages[before].text, "@Zoé, tu es là ?");
        assert_eq!(messages.len(), before + 2);
    }

    #[gpui::test]
    fn the_appearance_changes_at_once(cx: &mut TestAppContext) {
        let (_, _, cx) = open_app(cx);
        cx.update(|_, cx| crate::theme::init(false, cx));
        let theme = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                let theme = cx.theme();
                (theme.is_dark(), theme.primary, theme.font_size)
            })
        };
        let first = theme(cx);
        click(cx, "administration");
        click(cx, "tab-appearance");
        click(cx, "theme-classic_white");
        assert!(first.0 && !theme(cx).0);
        click(cx, "font-larger");
        assert_eq!(theme(cx).2, first.2 + gpui::px(1.0));
        click(cx, "accent-1");
        assert_ne!(theme(cx).1, first.1);
        // The field shows the color, and changes it once it is a whole one.
        click(cx, "accent-code");
        cx.simulate_keystrokes("end backspace");
        cx.simulate_input("0");
        cx.run_until_parked();
        let accent = cx.update(|_, cx| crate::theme::appearance(cx).accent());
        assert_eq!(accent, Some(0x7c_3a_e0));

        // The first font of the list, then one that this computer lacks.
        click(cx, "fonts");
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        let font = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                let chosen = crate::theme::appearance(cx).font().map(str::to_owned);
                (chosen, cx.theme().font_family.to_string())
            })
        };
        assert_eq!(font(cx), (Some("Inter".into()), "Inter".into()));
        cx.update(|_, cx| crate::theme::change(|it| it.set_font(Some("Absente")), cx))
            .unwrap();
        let (chosen, shown) = font(cx);
        assert_eq!(chosen.as_deref(), Some("Absente"));
        assert_ne!(shown, "Absente");

        click(cx, "reset-appearance");
        assert_eq!(theme(cx), first);
    }

    #[gpui::test]
    fn names_are_suggested_in_messages(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);

        let is_open = |cx: &mut VisualTestContext| cx.debug_bounds("suggestion-0").is_some();
        let before = demo.general().unwrap().len();

        cx.simulate_input("@");
        cx.run_until_parked();
        // Ada, Marcel, Zoé.
        cx.simulate_keystrokes("up up enter");
        cx.run_until_parked();
        assert!(!is_open(cx));
        cx.simulate_input("vois /bil");
        cx.run_until_parked();
        assert!(is_open(cx));
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        assert_eq!(demo.general().unwrap().len(), before);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let sent = demo.general().unwrap();
        assert_eq!(sent[before].text, "@Marcel vois /Bilan des ventes T4");

        // By a click, or not at all.
        cx.simulate_input("/");
        cx.run_until_parked();
        click(cx, "suggestion-1");
        cx.simulate_input("ou @");
        cx.run_until_parked();
        assert!(is_open(cx));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!is_open(cx));
        let before = demo.general().unwrap().len();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(
            demo.general().unwrap()[before].text,
            "/Refonte de la carte ou @"
        );
    }

    #[gpui::test]
    fn colleagues_are_written_to_from_anywhere(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        let press = |cx: &mut VisualTestContext, keys: &str| {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
        };
        let write = |cx: &mut VisualTestContext, text: &str| {
            cx.simulate_input(text);
            cx.run_until_parked();
        };
        let is_open = |cx: &mut VisualTestContext| cx.debug_bounds("palette").is_some();
        let route = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.route);
        // Nothing there has the cursor.
        click(cx, "administration");
        press(cx, crate::palette::SHORTCUT);
        assert!(is_open(cx));
        write(cx, "@ad");
        press(cx, "enter");
        // There is nothing to send yet.
        press(cx, "enter");
        assert!(is_open(cx));
        write(cx, "check les résultats du T2 dans /bil");
        press(cx, "tab");
        press(cx, "tab");
        assert!(is_open(cx));
        press(cx, "enter");
        assert!(!is_open(cx));
        let ada = demo.colleagues().unwrap()[0].clone();
        let journal = demo.journal(ada.conversation.id, 0).unwrap().entries;
        let expected = protocol::Event::HumanSaid {
            text: "check les résultats du T2 dans /Bilan des ventes T4".into(),
            channel: protocol::Channel::Private,
        };
        assert_eq!(journal.last().unwrap().event, expected);
        assert_eq!(route(cx), Route::Administration);

        // Those who are named together all read it.
        let before = demo.general().unwrap().len();
        press(cx, crate::palette::SHORTCUT);
        write(cx, "@Zoé vois avec @Ada ");
        press(cx, "enter");
        assert_eq!(demo.general().unwrap()[before].text, "@Zoé vois avec @Ada");
    }

    #[gpui::test]
    fn the_palette_leads_everywhere(cx: &mut TestAppContext) {
        let (_, view, cx) = open_app(cx);
        let press = |cx: &mut VisualTestContext, keys: &str| {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
        };
        let is_open = |cx: &mut VisualTestContext| cx.debug_bounds("palette").is_some();
        let route = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.route);
        click(cx, "open-palette");
        assert!(is_open(cx));
        press(cx, crate::palette::SHORTCUT);
        assert!(!is_open(cx));
        press(cx, crate::palette::SHORTCUT);
        press(cx, "escape");
        assert!(!is_open(cx));

        // After the general channel, Ada then Marcel.
        press(cx, crate::palette::SHORTCUT);
        press(cx, "down down enter");
        assert!(matches!(route(cx), Route::Channel(Place::Private { .. })));
        press(cx, crate::palette::SHORTCUT);
        cx.simulate_input("general");
        press(cx, "enter");
        assert_eq!(route(cx), Route::Channel(Place::General));
        press(cx, crate::palette::SHORTCUT);
        cx.simulate_input("coll");
        press(cx, "enter");
        assert!(cx.debug_bounds("save-colleague").is_some());
        // What is written there is not covered.
        press(cx, crate::palette::SHORTCUT);
        assert!(!is_open(cx));
    }

    #[gpui::test]
    fn only_projects_are_suggested_in_private(cx: &mut TestAppContext) {
        let (_, _, cx) = open_app(cx);
        click(cx, "channel-1");
        cx.simulate_input("@");
        cx.run_until_parked();
        assert!(cx.debug_bounds("suggestion-0").is_none());
        cx.simulate_input(" /");
        cx.run_until_parked();
        assert!(cx.debug_bounds("suggestion-1").is_some());
    }

    #[gpui::test]
    fn a_colleague_is_written_to_and_approved(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        click(cx, "channel-0");
        cx.simulate_input("Un brouillon");
        click(cx, "general");
        click(cx, "channel-0");
        click(cx, "send");

        let ada = demo.colleagues().unwrap()[0].clone();
        let journal = demo.journal(ada.conversation.id, 0).unwrap().entries;
        let expected = protocol::Event::HumanSaid {
            text: "Un brouillon".into(),
            channel: protocol::Channel::Private,
        };
        assert_eq!(journal.last().unwrap().event, expected);
        // Writing must not approve anything.
        let is_waiting = |state: &State| matches!(state, State::AwaitingApproval { .. });
        assert!(is_waiting(&ada.conversation.state));

        click(cx, "approve");
        assert!(!is_waiting(
            &demo.colleagues().unwrap()[0].conversation.state
        ));

        click(cx, "actions");
        click(cx, "journal");
        click(cx, "back");
        let route = view.read_with(cx, |view, _| view.route);
        assert!(matches!(route, Route::Channel(Place::Private { .. })));
    }

    #[gpui::test]
    fn a_mission_is_created_by_talking(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        let before = demo.missions().unwrap().len();
        click(cx, "channel-1");
        cx.simulate_input("Chaque matin, résume mes mails");
        click(cx, "send");
        assert_eq!(demo.missions().unwrap().len(), before);

        click(cx, "approve");
        let missions = demo.missions().unwrap();
        assert_eq!(missions.len(), before + 1);
        let created = missions.last().unwrap();
        assert_eq!(created.objective, "Chaque matin, résume mes mails");
        assert_eq!(created.status, protocol::MissionStatus::Active);
    }

    #[gpui::test]
    fn what_a_colleague_knows_is_changed(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        let id = demo.colleagues().unwrap()[0].conversation.id;
        let notes = || {
            let notes = demo.notes(id).unwrap().into_iter();
            notes
                .map(|note| (note.title, note.text))
                .collect::<Vec<_>>()
        };
        let before = notes();
        assert_eq!(before.len(), 2);
        click(cx, "channel-0");
        click(cx, "actions");
        click(cx, "memory");

        click(cx, "add-note");
        cx.simulate_input("Ville");
        click(cx, "note-text");
        cx.simulate_input("Lyon");
        click(cx, "cancel-note");
        assert_eq!(notes(), before);
        click(cx, "add-note");
        cx.simulate_input("Ville");
        click(cx, "note-text");
        cx.simulate_input("Lille");
        click(cx, "save-note");
        assert_eq!(notes()[2], ("Ville".into(), "Lille".into()));

        // One is not replaced by mistake.
        click(cx, "add-note");
        cx.simulate_input("Ville");
        click(cx, "note-text");
        cx.simulate_input("Paris");
        click(cx, "save-note");
        assert_eq!(notes()[2].1, "Lille");
        click(cx, "cancel-note");

        click(cx, "edit-note-2");
        cx.simulate_input("Oui, ");
        click(cx, "save-note");
        assert_eq!(notes()[2].1.replace("Oui,", "").trim(), "Lille");

        click(cx, "delete-note-2");
        click(cx, "cancel");
        assert_eq!(notes().len(), 3);
        click(cx, "delete-note-2");
        click(cx, "confirm");
        assert_eq!(notes(), before);
        // The dialog is still open.
        assert!(cx.debug_bounds("add-note").is_some());
    }

    #[gpui::test]
    fn messages_are_read_once_seen(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        let unread = || {
            let marcel = demo.colleagues().unwrap()[1].unread;
            (demo.general_unread().unwrap(), marcel)
        };
        // Behind other windows, nothing is seen.
        assert_eq!(unread(), (4, 3));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert_eq!(unread(), (0, 3));

        cx.deactivate_window();
        click(cx, "channel-1");
        assert_eq!(unread(), (0, 3));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert_eq!(unread(), (0, 0));

        // General is loaded, but another channel is shown.
        demo.announce("Du nouveau ?").unwrap();
        let live = view.read_with(cx, |view, _| view.live.clone());
        live.update(cx, |_, cx| cx.emit(protocol::Update::Everything));
        cx.run_until_parked();
        // Ada waits for an approval, and does not reply.
        assert_eq!(unread(), (2, 0));
        click(cx, "general");
        assert_eq!(unread(), (0, 0));
    }

    #[gpui::test]
    fn news_are_notified_unless_the_app_is_in_front(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_app_identity("test", "Test"));
        let (demo, view, cx) = open_app(cx);
        let marcel = demo.colleagues().unwrap()[1].clone();
        let say = |text: &str, cx: &mut VisualTestContext| {
            let text = text.into();
            demo.act(marcel.conversation.id, &Action::Say { text })
                .unwrap();
            let live = view.read_with(cx, |view, _| view.live.clone());
            live.update(cx, |_, cx| cx.emit(protocol::Update::Everything));
            cx.run_until_parked();
        };
        // What was already there is not news.
        assert!(cx.shown_system_notifications().is_empty());
        say("Tu es là ?", cx);
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].title.as_ref(), "Marcel");
        assert_eq!(shown[0].body.as_ref(), "Bien reçu, je m'en occupe.");

        // It asks for an approval, without a message.
        say("https://example.com", cx);
        let delivered = cx.delivered_system_notifications();
        assert_eq!(delivered.len(), 1, "the previous one is replaced");
        assert_eq!(delivered[0].body.as_ref(), tr!("state-approval"));

        cx.simulate_system_notification_response(SystemNotificationResponse {
            tag: delivered[0].tag.clone(),
            action_id: None,
        });
        cx.run_until_parked();
        let route = view.read_with(cx, |view, _| view.route);
        assert_eq!(route, Route::Channel(Place::private(&marcel)));

        let count = cx.shown_system_notifications().len();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        demo.announce("Du nouveau ?").unwrap();
        say("Merci", cx);
        assert_eq!(cx.shown_system_notifications().len(), count);
    }

    #[gpui::test]
    fn failures_are_explained_on_demand(cx: &mut TestAppContext) {
        let (_, _, cx) = open_app(cx);
        // Lines out of sight are not drawn.
        cx.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(2000.0)));
        click(cx, "channel-1");
        let is_shown = |cx: &mut VisualTestContext| cx.debug_bounds("reason-2-1").is_some();
        assert!(!is_shown(cx));
        click(cx, "failure-2");
        assert!(is_shown(cx) && cx.debug_bounds("reason-2-0").is_some());
        click(cx, "failure-2");
        assert!(!is_shown(cx));

        // What succeeded has nothing to explain.
        click(cx, "general");
        assert!(cx.debug_bounds("failure-2").is_none());
    }

    #[gpui::test]
    fn same_actions_are_told_on_demand(cx: &mut TestAppContext) {
        let (_, _, cx) = open_app(cx);
        cx.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(2000.0)));
        click(cx, "channel-2");
        assert!(cx.debug_bounds("reason-2-0").is_none());
        click(cx, "failure-2");
        // A line for each page.
        let height = cx.debug_bounds("reason-2-0").unwrap().size.height;
        assert!(height > gpui::px(50.0), "{height}");
        click(cx, "failure-2");
        assert!(cx.debug_bounds("reason-2-0").is_none());
    }

    #[gpui::test]
    fn the_model_changes_at_any_time(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        let ada = || demo.colleagues().unwrap()[0].clone();
        click(cx, "channel-0");
        click(cx, "model");
        click(cx, "model-mistral/mistral-large-4-0");
        let chosen = "mistral/mistral-large-4-0".to_owned();
        assert_eq!(ada().conversation.model, Some(chosen));
        // The rest of its work goes on as before.
        assert_eq!(ada().model, None);
        click(cx, "model");
        click(cx, "model-usual");
        assert_eq!(ada().conversation.model, None);

        click(cx, "missions");
        click(cx, "mission-1");
        click(cx, "model");
        click(cx, "model-anthropic/claude-opus-5-6");
        let mission = demo.missions().unwrap()[0].clone();
        assert_eq!(mission.model.as_deref(), Some("anthropic/claude-opus-5-6"));

        // Nobody in particular replies there.
        click(cx, "general");
        assert!(cx.debug_bounds("model").is_none());
        click(cx, "add-colleague");
        cx.simulate_input("Léon");
        click(cx, "model");
        click(cx, "model-anthropic/claude-haiku-5-5");
        click(cx, "save-colleague");
        let leon = demo.colleagues().unwrap()[3].clone();
        assert_eq!(leon.model.as_deref(), Some("anthropic/claude-haiku-5-5"));
    }

    #[gpui::test]
    fn a_new_colleague_can_be_written_to_at_once(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        click(cx, "add-colleague");
        cx.simulate_input("ada");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        // There is already one with this name.
        assert_eq!(demo.colleagues().unwrap().len(), 3);
        assert!(cx.debug_bounds("save-colleague").is_some());

        cx.simulate_keystrokes("backspace backspace backspace");
        cx.simulate_input("Léon");
        click(cx, "instructions");
        cx.simulate_input("Sois bref");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("et poli");
        click(cx, "save-colleague");
        let leon = demo.colleagues().unwrap()[3].clone();
        assert_eq!(leon.name, "Léon");
        assert_eq!(leon.instructions, "Sois bref\net poli");
        let route = view.read_with(cx, |view, _| view.route);
        assert_eq!(route, Route::Channel(Place::private(&leon)));

        cx.simulate_input("Bienvenue");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let leon = demo.colleagues().unwrap()[3].clone();
        assert_eq!(leon.conversation.journal_len, 3);
    }

    #[gpui::test]
    fn charts_are_drawn_in_messages(cx: &mut TestAppContext) {
        let (_, _, cx) = open_app(cx);
        click(cx, "channel-2");
        assert!(cx.debug_bounds("chart").is_none());
        click(cx, "channel-1");
        let chart = cx.debug_bounds("chart").unwrap().size;
        let ratio = chart.width / chart.height;
        assert!(
            (ratio - chart::WIDTH / chart::HEIGHT).abs() < 0.02,
            "{chart:?}"
        );
    }

    #[gpui::test]
    fn files_given_by_colleagues_are_saved(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        click(cx, "channel-1");
        let saved = crate::state::downloads().join("bilan.pdf");
        assert!(!saved.exists());
        cx.executor().allow_parking();
        click(cx, "file");
        assert!(cx.debug_bounds("page-0").is_some());
        // It is no text.
        assert!(cx.debug_bounds("edit-shown").is_none());
        click(cx, "save-shown");
        let content = std::fs::read(&saved).unwrap();
        let _ = std::fs::remove_file(&saved);
        assert_eq!(cx.opened_path(), Some(saved));
        assert_eq!(content, demo.file("ventes/bilan.pdf").unwrap());
    }

    /// Drops a file of this computer on what has this selector.
    fn drop_on(cx: &mut VisualTestContext, selector: &'static str, file: &Path) {
        let position = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_event(gpui::FileDropEvent::Entered {
            position,
            paths: gpui::ExternalPaths(std::iter::once(file.to_owned()).collect()),
        });
        cx.simulate_event(gpui::FileDropEvent::Submit { position });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn files_go_with_messages(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        click(cx, "channel-1");
        cx.executor().allow_parking();
        let name = format!("app-attached-{}.txt", std::process::id());
        let given = std::env::temp_dir().join(&name);
        std::fs::write(&given, "one").unwrap();
        let said = || {
            let id = demo.colleagues().unwrap()[1].conversation.id;
            let entries = demo.journal(id, 0).unwrap().entries.into_iter().rev();
            let mut said = entries.filter_map(|entry| match entry.event {
                protocol::Event::HumanSaid { text, .. } => Some(text),
                _ => None,
            });
            said.next().unwrap_or_default()
        };
        let block = |name: &str| format!("```file\npieces-jointes/{name}\n```");

        // Anywhere in the conversation, the text field included. Once is enough.
        drop_on(cx, "channel", &given);
        drop_on(cx, "draft", &given);
        assert!(cx.debug_bounds("attachment-0").is_some());
        assert!(cx.debug_bounds("attachment-1").is_none());
        cx.simulate_input("Résume ce fichier");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(said(), format!("Résume ce fichier\n\n{}", block(&name)));
        assert!(cx.debug_bounds("attachment-0").is_none());
        let path = format!("pieces-jointes/{name}");
        assert_eq!(demo.file(&path).unwrap(), b"one");

        // Another one of the same name replaces nothing, and needs no text.
        std::fs::write(&given, "two").unwrap();
        drop_on(cx, "channel", &given);
        click(cx, "send");
        let copy = name.replace(".txt", " (1).txt");
        assert_eq!(said(), block(&copy));
        assert_eq!(demo.file(&path).unwrap(), b"one");

        // Nothing is lost if a file can't be sent.
        drop_on(cx, "channel", &given);
        std::fs::remove_file(&given).unwrap();
        cx.simulate_input("Et là ?");
        click(cx, "send");
        assert_eq!(said(), block(&copy));
        click(cx, "detach-0");
        assert!(cx.debug_bounds("attachment-0").is_none());
        click(cx, "send");
        assert_eq!(said(), "Et là ?");
    }

    #[gpui::test]
    fn copied_images_and_files_go_with_messages(cx: &mut TestAppContext) {
        use gpui::{ClipboardEntry, ClipboardItem, ClipboardString, Image, ImageFormat};

        let (demo, _, cx) = open_app(cx);
        click(cx, "channel-1");
        cx.executor().allow_parking();
        let encoded = |format| {
            let mut content = std::io::Cursor::new(Vec::new());
            let image = image::RgbImage::from_pixel(2, 3, image::Rgb([255, 0, 0]));
            image.write_to(&mut content, format).unwrap();
            content.into_inner()
        };
        let paste = |cx: &mut VisualTestContext, entries: Vec<ClipboardEntry>| {
            cx.write_to_clipboard(ClipboardItem { entries });
            cx.simulate_keystrokes(if cfg!(target_os = "macos") {
                "cmd-v"
            } else {
                "ctrl-v"
            });
            cx.run_until_parked();
        };
        let sent = || {
            let files = demo.folder("pieces-jointes").unwrap().entries;
            let is_ours = |name: &String| name.starts_with("Screenshot ");
            let names = files.into_iter().map(|it| it.name).filter(is_ours);
            names.collect::<Vec<_>>()
        };
        click(cx, "draft");

        // Once is enough, and what comes with a text is that text.
        let tiff = encoded(image::ImageFormat::Tiff);
        let copied = Image::from_bytes(ImageFormat::Tiff, tiff);
        paste(cx, vec![ClipboardEntry::Image(copied.clone())]);
        paste(cx, vec![ClipboardEntry::Image(copied.clone())]);
        assert!(cx.debug_bounds("attachment-0").is_some());
        assert!(cx.debug_bounds("attachment-1").is_none());
        let text = ClipboardEntry::String(ClipboardString::new("Look".into()));
        paste(cx, vec![ClipboardEntry::Image(copied), text]);
        assert!(cx.debug_bounds("attachment-1").is_none());
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let [name] = sent().try_into().unwrap();
        assert!(name.ends_with(".png"), "{name}");
        let content = demo.file(&format!("pieces-jointes/{name}")).unwrap();
        let image = image::load_from_memory(&content).unwrap();
        assert_eq!((image.width(), image.height()), (2, 3));

        // Something else than an image is refused, and stays there.
        let broken = Image::from_bytes(ImageFormat::Webp, b"nothing".to_vec());
        paste(cx, vec![ClipboardEntry::Image(broken)]);
        click(cx, "send");
        assert!(cx.debug_bounds("attachment-0").is_some());
        assert_eq!(sent().len(), 1);
        click(cx, "detach-0");

        // The system also gives the path as a text.
        let given = std::env::temp_dir().join(format!("app-pasted-{}.txt", std::process::id()));
        std::fs::write(&given, "one").unwrap();
        let files = gpui::ExternalPaths(std::iter::once(given.clone()).collect());
        let path = ClipboardString::new(given.to_string_lossy().into_owned());
        paste(
            cx,
            vec![
                ClipboardEntry::ExternalPaths(files),
                ClipboardEntry::String(path),
            ],
        );
        assert!(cx.debug_bounds("attachment-0").is_some());
        click(cx, "send");
        std::fs::remove_file(&given).unwrap();
        assert!(cx.debug_bounds("attachment-0").is_none());
    }

    /// The API refuses this message: its file is already there, and stays with it.
    #[gpui::test]
    fn files_of_refused_messages_are_kept(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        click(cx, "channel-1");
        cx.executor().allow_parking();
        let name = format!("app-refused-{}.txt", std::process::id());
        let given = std::env::temp_dir().join(&name);
        std::fs::write(&given, "one").unwrap();
        drop_on(cx, "channel", &given);
        // Much quicker than typing it.
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("a".repeat(4_000)));
        cx.simulate_keystrokes("secondary-v");
        click(cx, "send");
        assert!(cx.debug_bounds("attachment-0").is_some());
        assert_eq!(demo.folder("pieces-jointes").unwrap().entries.len(), 1);
        std::fs::remove_file(&given).unwrap();
        // The text alone would be accepted.
        click(cx, "detach-0");
        click(cx, "send");
        let id = demo.colleagues().unwrap()[1].conversation.id;
        let entries = demo.journal(id, 0).unwrap().entries;
        assert!(entries.iter().any(|entry| {
            matches!(&entry.event, protocol::Event::HumanSaid { text, .. } if *text == "a".repeat(4_000))
        }));
    }

    #[gpui::test]
    fn the_workspace_is_browsed(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        click(cx, "workspace");
        let route = view.read_with(cx, |view, _| view.route);
        assert_eq!(route, Route::Workspace);
        // Neither a project nor inside one.
        assert!(cx.debug_bounds("tab-history").is_none());

        click(cx, "project-0");
        assert!(cx.debug_bounds("timeline").is_none());
        click(cx, "tab-history");
        assert!(cx.debug_bounds("timeline").is_some());
        click(cx, "tab-files");
        // The deliverables come first.
        click(cx, "folder-0");
        assert!(cx.debug_bounds("tab-history").is_none());

        let saved = crate::state::downloads().join("bilan-t4.pdf");
        cx.executor().allow_parking();
        click(cx, "file-0");
        click(cx, "save-shown");
        let content = std::fs::read(&saved).unwrap();
        let _ = std::fs::remove_file(&saved);
        assert_eq!(cx.opened_path(), Some(saved));
        assert_eq!(content, demo.file("ventes/bilan.pdf").unwrap());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        click(cx, "path-1");
        assert!(cx.debug_bounds("tab-history").is_some());
        click(cx, "path-0");
        assert!(cx.debug_bounds("project-1").is_some());
    }

    /// Shows a file as when the human clicks on it.
    fn show(cx: &mut VisualTestContext, path: &str) {
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let FileOpener(open) = cx.global();
            let open = Rc::clone(open);
            open(path, window, cx);
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn files_are_shown_in_the_app(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        cx.executor().allow_parking();
        let mut expect = |name: &str, content: &[u8], shown: &'static str| {
            let path = format!("vues/{name}");
            demo.save_file(&path, content, true).unwrap();
            show(cx, &path);
            assert!(cx.debug_bounds(shown).is_some(), "{name}");
        };
        expect("a.txt", b"Bonjour", "preview-text");
        expect("a.csv", b"Produit;Ventes\nTh\xe9;800", "preview-table");
        expect("vide.csv", b"", "preview-table");
        expect("a.png", b"not an image", "preview-image");
        let pdf = demo.file("ventes/bilan.pdf").unwrap();
        expect("a.pdf", &pdf, "picture-0");
        // It says what it can't show, and still saves it.
        expect("abime.pdf", b"%PDF-", "save-shown");
        assert!(cx.debug_bounds("preview-pages").is_none());

        // A text is changed, then shown again.
        demo.save_file("vues/a.md", b"# Un", true).unwrap();
        show(cx, "vues/a.md");
        assert!(cx.debug_bounds("preview-markdown").is_some());
        click(cx, "edit-shown");
        assert!(cx.debug_bounds("preview-markdown").is_none());
        cx.simulate_input("Titre\n");
        click(cx, "save-file");
        assert_eq!(demo.file("vues/a.md").unwrap(), b"Titre\n# Un");
        assert!(cx.debug_bounds("preview-markdown").is_some());

        // Those of the server are only read.
        demo.save_file("projets/a/sources/a.md", b"Un", true)
            .unwrap();
        show(cx, "projets/a/sources/a.md");
        assert!(cx.debug_bounds("preview-markdown").is_some());
        assert!(cx.debug_bounds("edit-shown").is_none());
    }

    #[gpui::test]
    fn the_human_manages_projects_and_files(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        cx.simulate_resize(gpui::size(gpui::px(1300.0), gpui::px(1600.0)));
        click(cx, "workspace");
        assert!(cx.debug_bounds("delete-folder").is_none());
        click(cx, "new-project");
        cx.simulate_input("Refonte de la carte");
        click(cx, "save-file");
        // Its name is taken: the dialog stays open.
        assert_eq!(demo.projects().unwrap().len(), 2);
        cx.simulate_input(" 2");
        click(cx, "save-file");
        let project = demo.projects().unwrap()[0].clone();
        assert_eq!(project.name, "Refonte de la carte 2");

        // Its folder does not exist yet, and has another path once renamed: it stays open.
        click(cx, "rename-folder");
        cx.simulate_input("Menu ");
        click(cx, "save-file");
        let project = demo.projects().unwrap()[0].clone();
        assert!(project.name.contains("Menu"), "{}", project.name);
        assert!(cx.debug_bounds("rename-folder").is_some());

        // It is open. What is dropped there explains it.
        let given = std::env::temp_dir().join(format!("app-given-{}.md", std::process::id()));
        std::fs::write(&given, "Blue").unwrap();
        cx.executor().allow_parking();
        let drop_file = |cx: &mut VisualTestContext| drop_on(cx, "files", &given);
        drop_file(cx);
        let folder = format!("{}/ressources", project.folder.unwrap());
        let names = || {
            let entries = demo.folder(&folder).unwrap().entries.into_iter();
            entries.map(|entry| entry.name).collect::<Vec<_>>()
        };
        let name = given.file_name().unwrap().to_str().unwrap();
        assert_eq!(names(), [name]);

        // The folder of resources is now shown. Nothing is replaced without asking.
        std::fs::write(&given, "Red").unwrap();
        drop_file(cx);
        let path = format!("{folder}/{name}");
        assert_eq!(demo.file(&path).unwrap(), b"Blue");
        click(cx, "confirm");
        assert_eq!(demo.file(&path).unwrap(), b"Red");
        std::fs::remove_file(&given).unwrap();

        click(cx, "edit-file-0");
        cx.simulate_input("Dark ");
        demo.save_file(&path, b"Green", true).unwrap();
        click(cx, "save-file");
        assert_eq!(demo.file(&path).unwrap(), b"Green");
        click(cx, "cancel-file");
        click(cx, "new-text");
        cx.simulate_input("a");
        click(cx, "save-file");
        assert_eq!(names()[0], "a.md");
        click(cx, "delete-file-0");
        click(cx, "confirm");
        assert_eq!(names(), [name]);

        // The project itself.
        click(cx, "path-1");
        click(cx, "delete-folder");
        click(cx, "confirm");
        assert_eq!(demo.projects().unwrap().len(), 2);
        assert!(cx.debug_bounds("project-1").is_some());
    }

    #[gpui::test]
    fn a_sprint_shows_that_a_colleague_is_busy(cx: &mut TestAppContext) {
        let (_, _, cx) = open_app(cx);
        assert!(cx.debug_bounds("busy").is_some());
        click(cx, "channel-1");
        assert!(cx.debug_bounds("sprint").is_none());
        click(cx, "channel-2");
        assert!(cx.debug_bounds("sprint").is_some());
        assert!(cx.debug_bounds("step-4").is_some());
    }

    #[gpui::test]
    fn replies_are_seen_coming(cx: &mut TestAppContext) {
        let (_, _, cx) = open_app(cx);
        let mut is_replying = |channel| {
            click(cx, channel);
            cx.debug_bounds("replying").is_some()
        };
        assert!(!is_replying("channel-1"));
        assert!(is_replying("channel-2"));
        // It waits for an approval.
        assert!(!is_replying("channel-0"));
    }

    #[gpui::test]
    fn a_mission_is_opened_from_what_it_reports(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        click(cx, "channel-2");
        click(cx, "report-3");
        let zoe = demo.colleagues().unwrap()[2].id;
        let missions = demo.missions().unwrap();
        let mission = missions
            .iter()
            .find(|mission| mission.colleague_id == Some(zoe));
        let route = view.read_with(cx, |view, _| view.route);
        assert_eq!(route, Route::Mission(mission.unwrap().id));
    }

    #[gpui::test]
    fn instructions_are_changed_unless_cancelled(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        let instructions = || demo.colleagues().unwrap()[0].instructions.clone();
        let before = instructions();
        click(cx, "channel-0");
        click(cx, "actions");
        click(cx, "configure");
        cx.simulate_input("Non. ");
        click(cx, "cancel-colleague");
        assert_eq!(instructions(), before);

        click(cx, "actions");
        click(cx, "configure");
        cx.simulate_input("Oui. ");
        click(cx, "save-colleague");
        let after = instructions();
        assert_ne!(after, before);
        assert!(after.contains("Oui.") && !after.contains("Non."));
        assert_eq!(after.replace("Oui.", "").trim(), before);
    }

    #[gpui::test]
    fn the_daily_round_is_scheduled(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        let round = |index: usize| demo.colleagues().unwrap()[index].round;
        let at = |hour| Some(jiff::civil::time(hour, 0, 0, 0));
        assert_eq!((round(0), round(1)), (at(9), None));
        // Ada: what is not touched stays.
        click(cx, "channel-0");
        assert!(cx.debug_bounds("promise-1").is_some());
        click(cx, "actions");
        click(cx, "configure");
        click(cx, "save-colleague");
        assert_eq!(round(0), at(9));

        click(cx, "actions");
        click(cx, "configure");
        click(cx, "round");
        cx.simulate_keystrokes("down enter");
        click(cx, "save-colleague");
        assert_eq!(round(0), at(10));
    }

    #[gpui::test]
    fn a_colleague_is_deleted_once_confirmed(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        let ada = demo.colleagues().unwrap()[0].id;
        click(cx, "channel-0");
        click(cx, "actions");
        click(cx, "delete");
        click(cx, "cancel");
        // Neither is a confirmation.
        click(cx, "actions");
        click(cx, "delete");
        cx.simulate_keystrokes("enter");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(demo.colleagues().unwrap().len(), 3);

        click(cx, "actions");
        click(cx, "delete");
        click(cx, "confirm");
        assert!(demo.colleagues().unwrap().iter().all(|c| c.id != ada));
        view.read_with(cx, |view, cx| {
            assert_eq!(view.route, Route::Channel(Place::General));
            assert_eq!(view.channels.len(), 1);
            assert_eq!(view.missions.read(cx).colleagues().len(), 2);
        });
        let missions = demo.missions().unwrap();
        assert!(missions.iter().all(|m| m.colleague_id != Some(ada)));
        assert!(cx.debug_bounds("actions").is_none());
        let toasts = cx.update(|window, cx| window.notifications(cx).len());
        assert_eq!(toasts, 1);
    }

    #[gpui::test]
    fn channel_of_a_colleague_deleted_elsewhere_is_closed(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        click(cx, "channel-1");
        click(cx, "actions");
        click(cx, "journal");
        // There is nobody else to give a conversation to.
        assert!(cx.debug_bounds("change-colleague").is_none());
        let marcel = demo.colleagues().unwrap()[1].id;
        demo.delete_colleague(marcel).unwrap();
        let live = view.read_with(cx, |view, _| view.live.clone());
        live.update(cx, |_, cx| cx.emit(protocol::Update::Everything));
        cx.run_until_parked();
        let route = view.read_with(cx, |view, _| view.route);
        assert_eq!(route, Route::Channel(Place::General));
    }

    #[gpui::test]
    fn a_mission_is_given_to_someone_else_or_nobody(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        let zoe = demo.colleagues().unwrap()[2].id;
        let id = demo.missions().unwrap()[0].id;
        click(cx, "missions");
        click(cx, "mission-1");

        click(cx, "change-colleague");
        // Already in charge of it.
        assert!(cx.debug_bounds("assign-0").is_none());
        click(cx, "assign-2");
        let mission = demo.mission(id).unwrap();
        assert_eq!(mission.colleague_id, Some(zoe));
        assert!(cx.debug_bounds("approve").is_none());

        click(cx, "change-colleague");
        click(cx, "unassign");
        let mission = demo.mission(id).unwrap();
        assert_eq!(mission.colleague_id, None);
        assert_eq!(mission.state, State::Unassigned);

        click(cx, "change-colleague");
        assert!(cx.debug_bounds("unassign").is_none());
        click(cx, "assign-0");
        assert!(demo.mission(id).unwrap().colleague_id.is_some());
    }

    #[gpui::test]
    fn a_mission_is_created_then_stopped(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        let before = demo.missions().unwrap().len();
        click(cx, "missions");
        click(cx, "add-mission");
        // Nothing to do yet.
        click(cx, "start-mission");
        assert_eq!(demo.missions().unwrap().len(), before);
        click(cx, "choose-2");
        click(cx, "objective");
        cx.simulate_input("Trie mes photos");
        click(cx, "start-mission");

        let mission = demo.missions().unwrap()[before].clone();
        assert_eq!(mission.objective, "Trie mes photos");
        assert_eq!(mission.colleague_id, Some(demo.colleagues().unwrap()[2].id));
        assert_eq!(mission.status, protocol::MissionStatus::Active);
        let route = view.read_with(cx, |view, _| view.route);
        assert_eq!(route, Route::Mission(mission.id));

        let status = || demo.mission(mission.id).unwrap().status;
        click(cx, "cancel-mission");
        click(cx, "cancel");
        assert_eq!(status(), protocol::MissionStatus::Active);
        click(cx, "cancel-mission");
        click(cx, "confirm");
        assert_eq!(status(), protocol::MissionStatus::Cancelled);
        assert!(cx.debug_bounds("cancel-mission").is_none());
    }

    #[gpui::test]
    fn spending_is_limited(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        let cap = || demo.administration().unwrap().colleagues[1].cap;
        click(cx, "administration");
        click(cx, "cap-1");
        cx.simulate_input("beaucoup");
        click(cx, "save-cap");
        assert_eq!(cap(), None);
        click(cx, "cancel-cap");

        click(cx, "cap-1");
        cx.simulate_input("2,50");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(cap(), Some(2_500_000));
        assert!(cx.debug_bounds("save-cap").is_none());

        click(cx, "cap-1");
        cx.simulate_keystrokes("end backspace backspace backspace backspace");
        click(cx, "save-cap");
        assert_eq!(cap(), None);
        let route = view.read_with(cx, |view, _| view.route);
        assert_eq!(route, Route::Administration);
    }

    #[gpui::test]
    fn commands_are_allowed_by_the_human(cx: &mut TestAppContext) {
        let folder = std::env::temp_dir().join(format!("app-test-{}", uuid::Uuid::new_v4()));
        cx.update(|cx| computer::init(Some(folder.join("computer.json")), cx));
        let (demo, _, cx) = open_app(cx);
        let is_enabled = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| !computer::is_refused(protocol::RUN_ON_COMPUTER, cx))
        };
        click(cx, "administration");
        click(cx, "tab-settings");
        click(cx, "run-commands");
        assert!(!is_enabled(cx));
        click(cx, "confirm");
        assert!(is_enabled(cx));
        click(cx, "run-commands");
        assert!(!is_enabled(cx));

        click(cx, "blocked-commands");
        cx.simulate_keystrokes("secondary-a backspace");
        cx.simulate_input("git push");
        click(cx, "save-blocked");
        let blocked = demo.administration().unwrap().blocked_commands;
        assert_eq!(blocked.unwrap(), ["git push"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[gpui::test]
    fn everyone_has_a_budget(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        let budget = || demo.administration().unwrap().budget.unwrap();
        let refresh = |cx: &mut VisualTestContext| {
            let live = view.read_with(cx, |view, _| view.live.clone());
            live.update(cx, |_, cx| cx.emit(protocol::Update::Everything));
            cx.run_until_parked();
        };
        let default = budget();
        click(cx, "administration");
        click(cx, "budget");
        click(cx, "budget-alert");
        cx.simulate_keystrokes("end 0");
        click(cx, "save-budget");
        // 800 %.
        assert_eq!(budget(), default);
        cx.simulate_keystrokes("backspace backspace backspace");
        click(cx, "budget-amount");
        cx.simulate_input("0,01");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let small = protocol::Budget {
            monthly: Some(10_000),
            alert: None,
        };
        assert_eq!(budget(), small);
        assert!(cx.debug_bounds("save-budget").is_none());

        // It is already spent: this is told everywhere.
        refresh(cx);
        click(cx, "channel-1");
        assert!(cx.debug_bounds("budget-notice").is_some());
        demo.set_budget(default).unwrap();
        refresh(cx);
        assert!(cx.debug_bounds("budget-notice").is_none());
    }

    #[gpui::test]
    fn a_colleague_is_sent_on_leave_then_called_back(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        let marcel = || demo.colleagues().unwrap()[1].clone();
        assert!(cx.debug_bounds("away").is_none());
        click(cx, "administration");
        click(cx, "tab-leaves");
        click(cx, "send-away-1");
        click(cx, "leave-1");
        let back = marcel().leave.unwrap().back;
        assert_eq!(back, jiff::ZonedDateTime::now().date().tomorrow().ok());
        assert!(cx.debug_bounds("away").is_some());

        // What is written meanwhile is kept, and nobody seems to reply.
        click(cx, "channel-1");
        cx.simulate_input("Bonnes vacances");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let live = view.read_with(cx, |view, _| view.live.clone());
        live.update(cx, |_, cx| cx.emit(protocol::Update::Everything));
        cx.run_until_parked();
        assert!(cx.debug_bounds("replying").is_none());

        click(cx, "administration");
        click(cx, "tab-leaves");
        click(cx, "call-back-1");
        assert_eq!(marcel().leave, None);
        assert!(cx.debug_bounds("away").is_none());
    }

    #[gpui::test]
    fn everyone_on_leave_is_called_back_by_a_message(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        let refresh = |cx: &mut VisualTestContext| {
            let live = view.read_with(cx, |view, _| view.live.clone());
            live.update(cx, |_, cx| cx.emit(protocol::Update::Everything));
            cx.run_until_parked();
        };
        assert!(cx.debug_bounds("notice").is_none());
        demo.forget_human();
        refresh(cx);
        assert!(cx.debug_bounds("notice").is_some());
        cx.simulate_input("Je suis de retour");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        refresh(cx);
        assert!(cx.debug_bounds("notice").is_none());
        assert!(!demo.general_channel().unwrap().away);

        let days = || demo.administration().unwrap().auto_leave.unwrap().days;
        assert_eq!(days(), Some(5));
        click(cx, "administration");
        click(cx, "tab-leaves");
        click(cx, "auto-leave");
        click(cx, "idle-14");
        assert_eq!(days(), Some(14));
        click(cx, "auto-leave");
        click(cx, "idle-never");
        assert_eq!(days(), None);
    }

    #[gpui::test]
    fn a_site_is_trusted_from_a_request_then_no_longer(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        let sites = || demo.administration().unwrap().sites;
        click(cx, "channel-1");
        click(cx, "draft");
        cx.simulate_input("https://www.flutter.dev/blog");
        click(cx, "send");
        click(cx, "trust");
        assert_eq!(sites(), ["flutter.dev"]);
        assert!(cx.debug_bounds("approve").is_none());

        click(cx, "administration");
        click(cx, "tab-sites");
        click(cx, "distrust-0");
        click(cx, "cancel");
        assert_eq!(sites().len(), 1);
        click(cx, "distrust-0");
        click(cx, "confirm");
        assert!(sites().is_empty());
        assert!(cx.debug_bounds("distrust-0").is_none());
    }

    #[gpui::test]
    fn a_plugin_is_tested_then_set_up_then_removed(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        let is_off =
            || demo.administration().unwrap().plugins[0].status == protocol::PluginStatus::Off;
        click(cx, "administration");
        click(cx, "tab-connectors");
        click(cx, "set-up-0");
        // Nothing is typed.
        click(cx, "save-plugin");
        assert!(is_off());
        click(cx, "setting-token");
        cx.simulate_input("12:ab");
        click(cx, "test-settings");
        assert!(is_off(), "a test keeps nothing");
        click(cx, "save-plugin");
        assert!(!is_off());
        assert!(cx.debug_bounds("save-plugin").is_none());
        assert!(cx.debug_bounds("link-0").is_some());

        let toasts =
            |cx: &mut VisualTestContext| cx.update(|window, cx| window.notifications(cx).len());
        let before = toasts(cx);
        click(cx, "test-0");
        assert_eq!(toasts(cx), before + 1);
        click(cx, "remove-0");
        click(cx, "confirm");
        assert!(is_off());
    }

    #[gpui::test]
    fn an_account_is_added_then_given_to_some_colleagues(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        let accounts = || demo.administration().unwrap().plugins.remove(3).accounts;
        let url = "http://10.0.0.1:9090";
        click(cx, "administration");
        click(cx, "tab-connectors");
        click(cx, "set-up-3");
        assert!(cx.debug_bounds("account-name").is_none());
        click(cx, "setting-url");
        cx.simulate_input(url);
        click(cx, "save-plugin");
        assert_eq!(accounts().len(), 1);

        click(cx, "add-account-3");
        click(cx, "setting-url");
        cx.simulate_input(url);
        // It needs a name.
        click(cx, "save-plugin");
        assert_eq!(accounts().len(), 1);
        click(cx, "account-name");
        cx.simulate_input("Home");
        click(cx, "save-plugin");
        assert_eq!(accounts()[1].name, "Home");
        assert_eq!(accounts()[1].colleagues, None);

        click(cx, "change-account-3-1");
        assert!(cx.debug_bounds("for-colleague-0").is_none());
        click(cx, "for-all");
        click(cx, "for-colleague-0");
        click(cx, "account-name");
        cx.simulate_input("2");
        click(cx, "save-account");
        assert!(cx.debug_bounds("save-account").is_none());
        let known = demo.colleagues().unwrap();
        let allowed = accounts()[1].colleagues.clone().unwrap();
        assert_eq!(accounts()[1].name, "Home2");
        assert_eq!(allowed.len(), known.len() - 1);
        assert!(!allowed.contains(&known[0].id));

        click(cx, "remove-3-1");
        click(cx, "confirm");
        assert_eq!(accounts().len(), 1);
    }

    #[gpui::test]
    fn an_optional_setting_can_be_left_out(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        click(cx, "administration");
        click(cx, "tab-connectors");
        click(cx, "set-up-4");
        for (setting, value) in [
            ("setting-address", "ada@example.com"),
            ("setting-password", "secret"),
            ("setting-imap", "imap.example.com"),
        ] {
            click(cx, setting);
            cx.simulate_input(value);
        }
        click(cx, "save-plugin");
        let accounts = || demo.administration().unwrap().plugins.remove(4).accounts;
        assert!(accounts().is_empty());
        click(cx, "setting-smtp");
        cx.simulate_input("smtp.example.com");
        click(cx, "save-plugin");
        assert_eq!(accounts().len(), 1);
    }

    #[gpui::test]
    fn tools_are_chosen_one_by_one(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        click(cx, "administration");
        click(cx, "tab-connectors");
        click(cx, "set-up-5");
        click(cx, "setting-url");
        cx.simulate_input("https://example.com/mcp");
        // Even the first account needs a name.
        click(cx, "save-plugin");
        let plugin = || demo.administration().unwrap().plugins.remove(5);
        assert!(plugin().accounts.is_empty());
        click(cx, "account-name");
        cx.simulate_input("GitHub");
        click(cx, "save-plugin");
        assert_eq!(plugin().accounts[0].name, "GitHub");

        click(cx, "choose-tools-5");
        click(cx, "tool-0");
        click(cx, "tool-1");
        click(cx, "tool-free-0");
        click(cx, "save-tools");
        let access = || -> Vec<_> {
            let tools = plugin().accounts.remove(0).tools;
            tools.into_iter().map(|tool| tool.access).collect()
        };
        use protocol::ToolAccess::{Always, Ask, Off};
        assert_eq!(access(), [Always, Ask, Off]);
        click(cx, "choose-tools-5");
        click(cx, "tool-0");
        click(cx, "save-tools");
        assert_eq!(access(), [Off, Ask, Off]);
    }

    #[gpui::test]
    fn a_key_on_several_lines_is_pasted_whole(cx: &mut TestAppContext) {
        let (demo, _, cx) = open_app(cx);
        click(cx, "administration");
        click(cx, "tab-connectors");
        click(cx, "set-up-1");
        let command = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        let key = "{\n  \"client_email\": \"ada@example.com\",\n  \"private_key\": \"a\\nb\"\n}\n";
        // The other field can't be copied.
        click(cx, "setting-calendar");
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(key.into()));
        cx.simulate_keystrokes(&format!("{command}-v"));
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("nothing".into()));
        cx.simulate_keystrokes(&format!("{command}-a {command}-c"));
        let pasted = cx.read_from_clipboard().unwrap().text().unwrap();
        let without_spaces = |text: &str| text.split_whitespace().collect::<String>();
        assert_eq!(without_spaces(&pasted), without_spaces(key));

        click(cx, "setting-key");
        cx.simulate_input("{}");
        click(cx, "save-plugin");
        let status = demo.administration().unwrap().plugins[1].status.clone();
        assert!(matches!(status, protocol::PluginStatus::On { .. }));
    }

    #[gpui::test]
    fn the_language_changes_at_once(cx: &mut TestAppContext) {
        use crate::i18n::{Language, choice, language, tr};

        let (_, _, cx) = open_app(cx);
        assert_eq!(language(), Language::English);
        click(cx, "administration");
        click(cx, "tab-settings");
        click(cx, "language-fr");
        assert_eq!(tr!("write"), "Écrire un message");
        click(cx, "language-system");
        assert_eq!(choice(), None);
    }
}
