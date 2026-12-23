use gpui::{
    Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName;
use protocol::Mission;

use crate::components::{error_alert, status_tag, top_bar};
use crate::i18n::tr;
use crate::labels;
use crate::mission_form::{Created, MissionForm};
use crate::route::{Navigate, Route};
use crate::state::Missions;

/// The list of missions.
pub struct MissionsScreen {
    missions: Entity<Missions>,
}

impl EventEmitter<Navigate> for MissionsScreen {}

impl MissionsScreen {
    pub fn new(missions: Entity<Missions>, cx: &mut Context<Self>) -> Self {
        cx.observe(&missions, |_, _, cx| cx.notify()).detach();
        Self { missions }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = MissionForm::open(self.missions.clone(), window, cx);
        cx.subscribe(&form, |_, _, Created(mission), cx| {
            cx.emit(Navigate(Route::Mission(mission.id)));
        })
        .detach();
    }

    fn row(&self, index: usize, mission: &Mission, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let hover = theme.list_hover;
        let id = mission.id;
        let missions = self.missions.read(cx);
        let name = mission
            .colleague_id
            .and_then(|id| missions.colleague_name(id));
        let details = std::iter::once(labels::colleague(mission, name))
            .chain(labels::state(mission))
            .collect::<Vec<_>>()
            .join(" · ");

        h_flex()
            .id(("mission", index))
            .debug_selector(|| format!("mission-{index}"))
            .px_4()
            .py_3()
            .gap_4()
            .justify_between()
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Navigate(Route::Mission(id)))))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(mission.objective.clone())
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(details),
                    ),
            )
            .child(status_tag(mission.status))
    }
}

impl Render for MissionsScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.missions.read(cx);
        let missions = state.sorted();
        let message = match &missions {
            // The error says enough.
            None if state.error().is_some() => None,
            None => Some(tr!("loading")),
            Some(missions) if missions.is_empty() => Some(tr!("no-mission")),
            Some(_) => None,
        };
        let rows: Vec<_> = missions
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(index, mission)| self.row(index, mission, cx))
            .collect();

        v_flex()
            .size_full()
            .child(top_bar(
                h_flex()
                    .w_full()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr!("missions")),
                    )
                    .child(
                        Button::new("add-mission")
                            .debug_selector(|| "add-mission".into())
                            .primary()
                            .small()
                            .icon(IconName::Plus)
                            .label(tr!("new-mission"))
                            // Someone has to do it.
                            .disabled(state.colleagues().is_empty())
                            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                    )
                    .into_any_element(),
                cx,
            ))
            .child(
                div().flex_1().min_h_0().child(
                    v_flex()
                        .size_full()
                        .p_6()
                        .gap_3()
                        .children(state.error().map(error_alert))
                        .children(message)
                        .children(rows)
                        .overflow_y_scrollbar(),
                ),
            )
    }
}
