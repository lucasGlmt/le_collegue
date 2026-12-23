use std::sync::Arc;

use client::Api;
use gpui::{
    AnyView, AppContext, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Selectable, h_flex, v_flex};

use crate::labels;
use crate::route::{Navigate, Route};
use crate::screens::{MissionScreen, MissionsScreen};
use crate::state::Missions;

/// The frame around screens, which also decides which one is shown.
pub struct AppView {
    api: Arc<dyn Api>,
    missions: Entity<Missions>,
    route: Route,
    screen: AnyView,
    /// Listens to the screen.
    _navigation: Subscription,
}

impl AppView {
    pub fn new(api: Arc<dyn Api>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let missions = cx.new(|cx| Missions::new(Arc::clone(&api), cx));
        cx.observe(&missions, |_, _, cx| cx.notify()).detach();

        let route = Route::Missions;
        let (screen, navigation) = open(route, &api, &missions, window, cx);
        Self {
            api,
            missions,
            route,
            screen,
            _navigation: navigation,
        }
    }

    fn navigate(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        let (screen, navigation) = open(route, &self.api, &self.missions, window, cx);
        self.route = route;
        self.screen = screen;
        self._navigation = navigation;
        cx.notify();
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let label = labels::missions_link(self.missions.read(cx).waiting());

        v_flex()
            .w(px(220.0))
            .flex_none()
            .p_3()
            .gap_4()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(div().px_2().text_lg().child("Le Collègue"))
            .child(
                Button::new("missions-link")
                    .ghost()
                    .label(label)
                    .selected(self.route == Route::Missions)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.navigate(Route::Missions, window, cx);
                    })),
            )
    }
}

/// Creates the screen of a route. This is where new screens are added.
fn open(
    route: Route,
    api: &Arc<dyn Api>,
    missions: &Entity<Missions>,
    window: &mut Window,
    cx: &mut Context<AppView>,
) -> (AnyView, Subscription) {
    match route {
        Route::Missions => show(
            cx.new(|cx| MissionsScreen::new(missions.clone(), cx)),
            window,
            cx,
        ),
        Route::Mission(id) => show(
            cx.new(|cx| MissionScreen::new(Arc::clone(api), id, window, cx)),
            window,
            cx,
        ),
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
            .child(div().flex_1().min_w_0().child(self.screen.clone()))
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
        let (view, cx) = cx.add_window_view(|window, cx| AppView::new(api, window, cx));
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
}
