//! What colleagues cost.

use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use gpui_component::button::Button;
use gpui_component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use protocol::{Administration, ColleagueSpending, DaySpending, MissionSpending};

use super::{AdministrationScreen, title};
use crate::budget_form::BudgetForm;
use crate::cap_form::CapForm;
use crate::components::{Bar, bar_chart, meter};
use crate::i18n::tr;
use crate::labels;
use crate::route::{Navigate, Route};

/// Missions beyond these ones cost less.
const MAX_MISSIONS: usize = 5;

impl AdministrationScreen {
    pub(super) fn spending(&self, known: &Administration, cx: &Context<Self>) -> Div {
        let has_price = known.setup.price.is_some();
        let colleagues: Vec<_> = known
            .colleagues
            .iter()
            .enumerate()
            .map(|(index, spending)| self.colleague(index, spending, has_price, cx))
            .collect();
        let costly = known.missions.iter().take(MAX_MISSIONS).enumerate();
        let missions: Vec<_> = costly
            .map(|(index, spending)| Self::mission(index, spending, cx))
            .collect();
        v_flex()
            .gap_8()
            .child(self.month(known, cx))
            .child(
                v_flex()
                    .gap_2()
                    .child(title(tr!("last-days")))
                    .child(days(&known.days, cx)),
            )
            .children((!colleagues.is_empty()).then(|| {
                v_flex()
                    .child(title(tr!("by-colleague")))
                    .children(colleagues)
            }))
            .children((!missions.is_empty()).then(|| {
                v_flex()
                    .child(title(tr!("costliest-missions")))
                    .children(missions)
            }))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr!("spending-help")),
            )
    }

    fn month(&self, known: &Administration, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let month = known.month;
        // A server of a previous version has none.
        let budget = known.budget.map(|budget| {
            let button = Button::new("budget")
                .debug_selector(|| "budget".into())
                .small()
                .label(tr!("budget-ask"))
                // It would have no effect.
                .disabled(known.setup.price.is_none() && budget.monthly.is_none())
                .on_click(cx.listener(move |this, _, window, cx| {
                    BudgetForm::open(this.overview.clone(), budget, window, cx);
                }));
            let usage = budget.monthly.map(|monthly| {
                let alert = self.missions.read(cx).budget_alert();
                v_flex()
                    .gap_2()
                    .child(tr!(
                        "cap-usage",
                        cost = labels::money(month.cost),
                        cap = labels::money(monthly)
                    ))
                    .child(meter(month.cost, monthly, cx))
                    .children(alert.map(|alert| {
                        div()
                            .text_sm()
                            .text_color(theme.warning)
                            .child(labels::budget_alert(alert))
                    }))
            });
            v_flex()
                .pt_2()
                .gap_3()
                .children(usage)
                .child(h_flex().child(button))
        });
        v_flex()
            .gap_1()
            .child(title(tr!("this-month")))
            .child(
                div()
                    .text_3xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(labels::money(month.cost)),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(labels::requests(&month)),
            )
            .children(
                (month.unpriced > 0 || known.setup.price.is_none()).then(|| {
                    div()
                        .text_sm()
                        .text_color(theme.warning)
                        .child(tr!("unknown-price"))
                }),
            )
            .children(budget)
    }

    fn colleague(
        &self,
        index: usize,
        spending: &ColleagueSpending,
        has_price: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let missions = self.missions.read(cx);
        let name = match spending.colleague_id {
            None => tr!("deleted-colleagues"),
            Some(id) => missions
                .colleague_name(id)
                .map_or_else(|| tr!("unknown-colleague"), str::to_owned),
        };
        let cost = spending.spent.cost;
        let cap = spending.cap;
        let is_reached = cap.is_some_and(|cap| cost >= cap);
        let amount = match cap {
            Some(cap) => tr!(
                "cap-usage",
                cost = labels::money(cost),
                cap = labels::money(cap)
            ),
            None => labels::money(cost),
        };
        let button = spending.colleague_id.map(|id| {
            let name = name.clone();
            Button::new(("cap", index))
                .debug_selector(move || format!("cap-{index}"))
                .small()
                .label(tr!("cap-ask"))
                // It would have no effect.
                .disabled(!has_price && cap.is_none())
                .on_click(cx.listener(move |this, _, window, cx| {
                    CapForm::open(this.overview.clone(), (id, &name), cap, window, cx);
                }))
        });

        h_flex()
            .py_3()
            .gap_4()
            .border_b_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_4()
                            .child(div().min_w_0().truncate().child(name))
                            .child(div().flex_none().child(amount)),
                    )
                    .children(cap.map(|cap| meter(cost, cap, cx)))
                    .children(is_reached.then(|| {
                        div()
                            .text_sm()
                            .text_color(theme.warning)
                            .child(tr!("cap-reached"))
                    })),
            )
            .child(
                h_flex()
                    .w(px(96.0))
                    .flex_none()
                    .justify_end()
                    .children(button),
            )
    }

    fn mission(
        index: usize,
        spending: &MissionSpending,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let hover = theme.list_hover;
        let id = spending.mission_id;
        h_flex()
            .id(("costly", index))
            .debug_selector(move || format!("costly-{index}"))
            .py_3()
            .gap_4()
            .justify_between()
            .border_b_1()
            .border_color(theme.border)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Navigate(Route::Mission(id)))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(spending.objective.lines().next().unwrap_or("").to_owned()),
            )
            .child(div().flex_none().child(labels::money(spending.spent.cost)))
    }
}

fn days(days: &[DaySpending], cx: &Context<AdministrationScreen>) -> impl IntoElement + use<> {
    let highest = days.iter().map(|day| day.spent.cost).max().unwrap_or(0);
    // Today is the last one, on the server.
    let today = days.last().map(|day| day.date).unwrap_or_default();
    let name = |day: Option<&DaySpending>| {
        day.map(|day| labels::day(day.date, today))
            .unwrap_or_default()
    };
    let ends = (name(days.first()), name(days.last()));
    let bars = days
        .iter()
        .map(|day| Bar {
            value: day.spent.cost,
            details: tr!(
                "day-cost",
                day = labels::day(day.date, today),
                cost = labels::money(day.spent.cost)
            ),
        })
        .collect();
    bar_chart(
        bars,
        tr!("highest-cost", cost = labels::money(highest)),
        ends,
        cx,
    )
}
