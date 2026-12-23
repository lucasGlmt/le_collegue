use std::collections::HashMap;
use std::sync::Arc;

use client::Api;
use gpui::{
    AnyView, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{ActiveTheme, h_flex, v_flex};

use crate::route::{Navigate, Route};
use crate::screens::{ChannelScreen, MissionScreen, MissionsScreen};
use crate::state::{Live, Missions, Place, is_waiting};
use crate::{labels, theme as colors};

/// The frame around screens, which also decides which one is shown.
pub struct AppView {
    api: Arc<dyn Api>,
    live: Entity<Live>,
    missions: Entity<Missions>,
    route: Route,
    screen: AnyView,
    /// Listens to the screen.
    _navigation: Subscription,
    /// Those already opened, to keep what is being written there.
    channels: HashMap<Place, Entity<ChannelScreen>>,
}

impl AppView {
    pub fn new(
        api: Arc<dyn Api>,
        live: Entity<Live>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let missions = cx.new(|cx| Missions::new(Arc::clone(&api), &live, cx));
        cx.observe(&missions, |_, _, cx| cx.notify()).detach();

        let general = cx.new(|cx| {
            let api = Arc::clone(&api);
            ChannelScreen::new(api, &live, missions.clone(), Place::General, window, cx)
        });
        general.update(cx, |general, cx| general.enter(window, cx));
        let (screen, navigation) = show(general.clone(), window, cx);
        Self {
            api,
            live,
            missions,
            route: Route::Channel(Place::General),
            screen,
            _navigation: navigation,
            channels: HashMap::from([(Place::General, general)]),
        }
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
            let screen =
                cx.new(|cx| MissionScreen::new(Arc::clone(&api), live, id, back, window, cx));
            show(screen, window, cx)
        };
        match route {
            Route::Missions => show(cx.new(|cx| MissionsScreen::new(missions, cx)), window, cx),
            Route::Mission(id) => mission(id, Route::Missions, window, cx),
            Route::Conversation { id, place } => mission(id, Route::Channel(place), window, cx),
            Route::Channel(place) => {
                let screen = self.channels.entry(place).or_insert_with(|| {
                    cx.new(|cx| ChannelScreen::new(api, live, missions, place, window, cx))
                });
                let screen = screen.clone();
                screen.update(cx, |screen, cx| screen.enter(window, cx));
                show(screen, window, cx)
            }
        }
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let missions = self.missions.read(cx);
        let general = self.link(
            "general",
            "Général".into(),
            missions.general_unread(),
            false,
            Route::Channel(Place::General),
            cx,
        );
        let colleagues: Vec<_> = missions
            .colleagues()
            .iter()
            .enumerate()
            .map(|(index, colleague)| {
                let place = Place::Private {
                    colleague: colleague.id,
                    conversation: colleague.conversation.id,
                };
                let is_waiting = is_waiting(&colleague.conversation);
                let name = format!("channel-{index}");
                self.link(
                    &name,
                    colleague.name.clone(),
                    colleague.unread,
                    is_waiting,
                    Route::Channel(place),
                    cx,
                )
            })
            .collect();
        let label = labels::missions_link(missions.waiting());
        let missions = self.link("missions", label, 0, false, Route::Missions, cx);

        v_flex()
            .w(px(220.0))
            .h_full()
            .flex_none()
            .p_3()
            .gap_4()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(div().px_2().text_lg().child("Le Collègue"))
            .child(
                div().flex_1().min_h_0().child(
                    v_flex()
                        .size_full()
                        .gap_1()
                        .child(general)
                        .child(
                            div()
                                .px_2()
                                .pt_3()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Collègues"),
                        )
                        .children(colleagues)
                        .overflow_y_scrollbar(),
                ),
            )
            .child(missions)
    }

    /// A line of the sidebar, with the number of unread messages, and a dot if
    /// the human is expected there.
    fn link(
        &self,
        name: &str,
        label: String,
        unread: usize,
        is_waiting: bool,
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
        let selector = name.to_owned();
        let link = h_flex()
            .id(gpui::SharedString::from(name.to_owned()))
            .debug_selector(move || selector)
            .w_full()
            .flex_none()
            .px_2()
            .py_1()
            .gap_2()
            .justify_between()
            .rounded_md()
            .cursor_pointer()
            .hover(move |style| style.bg(highlight))
            .on_click(cx.listener(move |this, _, window, cx| this.navigate(route, window, cx)))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .children((unread > 0).then(|| {
                div()
                    .flex_none()
                    .px_2()
                    .rounded_full()
                    .bg(colors::human_message())
                    .text_xs()
                    .child(unread.to_string())
            }))
            .children(is_waiting.then(|| {
                div()
                    .flex_none()
                    .size(px(8.0))
                    .rounded_full()
                    .bg(theme.warning)
            }));
        if is_open { link.bg(highlight) } else { link }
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

impl Render for AppView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .items_stretch()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.sidebar(cx))
            .child(div().flex_1().min_w_0().h_full().child(self.screen.clone()))
    }
}

#[cfg(test)]
mod tests {
    use client::Demo;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use protocol::State;

    use super::*;

    fn open_app(cx: &mut TestAppContext) -> (Arc<Demo>, Entity<AppView>, &mut VisualTestContext) {
        cx.update(gpui_component::init);
        let demo = Arc::new(Demo::new());
        let api = Arc::clone(&demo);
        let live = cx.new(|_| Live::silent());
        let (view, cx) = cx.add_window_view(|window, cx| AppView::new(api, live, window, cx));
        cx.run_until_parked();
        (demo, view, cx)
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

        click(cx, "journal");
        click(cx, "back");
        let route = view.read_with(cx, |view, _| view.route);
        assert!(matches!(route, Route::Channel(Place::Private { .. })));
    }

    #[gpui::test]
    fn messages_are_read_once_seen(cx: &mut TestAppContext) {
        let (demo, view, cx) = open_app(cx);
        let unread = || {
            let marcel = demo.colleagues().unwrap()[1].unread;
            (demo.general_unread().unwrap(), marcel)
        };
        // Behind other windows, nothing is seen.
        assert_eq!(unread(), (4, 2));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert_eq!(unread(), (0, 2));

        cx.deactivate_window();
        click(cx, "channel-1");
        assert_eq!(unread(), (0, 2));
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
}
