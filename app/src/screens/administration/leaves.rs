//! When colleagues are on leave.

use gpui::{
    Anchor, Context, Div, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
};
use gpui_component::button::Button;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{ActiveTheme, Sizable, h_flex, v_flex};
use jiff::civil::{Date, Weekday};
use jiff::{ToSpan, ZonedDateTime};
use protocol::{Colleague, Leave};
use uuid::Uuid;

use super::{AdministrationScreen, title};
use crate::components::presence;
use crate::i18n::tr;
use crate::labels;

impl AdministrationScreen {
    pub(super) fn leaves(&self, cx: &Context<Self>) -> Div {
        let missions = self.missions.read(cx);
        let colleagues = missions.colleagues().iter().enumerate();
        let lines = colleagues.map(|(index, colleague)| {
            let is_busy = missions.busy(colleague.id).is_some();
            Self::leave(index, colleague, is_busy, cx)
        });
        let lines: Vec<_> = lines.collect();
        v_flex()
            .child(title(tr!("leaves")))
            .child(
                div()
                    .pt_1()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr!("leaves-help")),
            )
            .children(lines.is_empty().then(|| {
                div()
                    .py_3()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr!("leaves-nobody"))
            }))
            .children(lines)
    }

    fn leave(
        index: usize,
        colleague: &Colleague,
        is_busy: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let state = match colleague.leave {
            Some(leave) => labels::leave(leave),
            None => tr!("present"),
        };
        let button = match colleague.leave {
            Some(_) => Self::call_back(index, colleague.id, cx).into_any_element(),
            None => Self::send_away(index, colleague.id, cx).into_any_element(),
        };
        h_flex()
            .py_3()
            .gap_3()
            .border_b_1()
            .border_color(theme.border)
            .child(presence(&colleague.conversation, is_busy, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(colleague.name.clone()))
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(state),
                    ),
            )
            .child(div().flex_none().child(button))
    }

    fn call_back(index: usize, id: Uuid, cx: &Context<Self>) -> impl IntoElement + use<> {
        Button::new(("call-back", index))
            .debug_selector(move || format!("call-back-{index}"))
            .small()
            .label(tr!("leave-end"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.set_leave(id, None, window, cx);
            }))
    }

    /// Chooses until when.
    fn send_away(index: usize, id: Uuid, cx: &Context<Self>) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        Button::new(("send-away", index))
            .debug_selector(move || format!("send-away-{index}"))
            .small()
            .label(tr!("leave-start"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let choices = choices(ZonedDateTime::now().date()).into_iter().enumerate();
                choices.fold(menu, |menu, (rank, (label, back))| {
                    let (this, shown) = (this.clone(), label.clone());
                    let item = PopupMenuItem::element(move |_, _| {
                        div()
                            .debug_selector(move || format!("leave-{rank}"))
                            .child(shown.clone())
                    });
                    menu.item(
                        item.accessibility_label(label)
                            .on_click(move |_, window, cx| {
                                // Fails if the screen was closed.
                                let _ = this.update(cx, |this, cx| {
                                    this.set_leave(id, Some(Leave { back }), window, cx);
                                });
                            }),
                    )
                })
            })
    }

    fn set_leave(
        &self,
        id: Uuid,
        leave: Option<Leave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = labels::name(self.missions.read(cx).colleague_name(id));
        let done = match leave {
            Some(_) => tr!("leave-started", name = name),
            None => tr!("leave-ended", name = name),
        };
        let saved = self
            .missions
            .update(cx, |missions, cx| missions.set_leave(id, leave, cx));
        let saved = cx.spawn(async move |_, _| saved.await.map(drop));
        Self::report(saved, done, window, cx);
    }
}

/// How long a leave can be, with the day the colleague is back. `None` until the human says so.
fn choices(today: Date) -> Vec<(String, Option<Date>)> {
    let after = |days: i64| today.saturating_add(days.days());
    let monday = today.nth_weekday(1, Weekday::Monday).unwrap_or(after(7));
    let mut days = vec![after(1), monday, after(7), after(14), after(28)];
    days.sort_unstable();
    days.dedup();
    let days = days.into_iter().map(|back| {
        let label = tr!("leave-until", day = labels::date(back));
        (label, Some(back))
    });
    std::iter::once((tr!("leave-endless"), None))
        .chain(days)
        .collect()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn leaves_end_after_today() {
        // A Sunday, then a Monday.
        for (today, count) in [(date(2027, 1, 3), 5), (date(2027, 1, 4), 5)] {
            let choices = choices(today);
            assert_eq!(choices[0].1, None);
            assert_eq!(choices.len(), count);
            let days = choices[1..].iter().map(|(_, back)| back.unwrap());
            assert!(days.clone().all(|day| day > today) && days.is_sorted());
        }
    }
}
