use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt, AnyElement, App, ElementId, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, Rems, RenderOnce, Styled, Transformation, Window, div, percentage,
    px, relative, rems,
};
use gpui_base::motion::{Transition, transition};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName;
use protocol::{Mission, Sprint, StepStatus};

use crate::i18n::tr;
use crate::state::{is_waiting, is_working};

/// Height of a line, the same as in messages.
const LINE: Rems = rems(1.5);

const TURN: Duration = Duration::from_millis(1000);

const GROWTH: Duration = Duration::from_millis(600);

/// What happens to the active step of a sprint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// It is being done.
    Working,
    /// It needs the human.
    Waiting,
    /// Nobody works on it for now.
    Still,
}

impl Pace {
    /// The one of a mission, `None` if it is not known.
    pub fn of(mission: Option<&Mission>) -> Self {
        match mission {
            Some(mission) if is_waiting(mission) => Self::Waiting,
            Some(mission) if is_working(mission) => Self::Working,
            _ => Self::Still,
        }
    }
}

/// The steps of a long task, and where it stands. `id` is unique in the screen.
pub fn sprint(id: ElementId, sprint: &Sprint, pace: Pace, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (done, count) = (sprint.done(), sprint.steps.len());
    let is_given_up = sprint.current().is_none() && done < count;
    let color = match (is_given_up, done == count) {
        (true, _) => theme.muted_foreground,
        (_, true) => theme.success,
        _ => theme.ring,
    };
    #[allow(clippy::cast_precision_loss)] // There are a few steps.
    let progress = done as f32 / count.max(1) as f32;

    let steps = sprint.steps.iter().enumerate().map(|(index, step)| {
        let is_pending = step.status == StepStatus::Pending;
        let is_active = step.status == StepStatus::Active;
        // Leads to the next one.
        let path = (index + 1 < count).then(|| {
            let color = match step.status {
                StepStatus::Done => theme.success.opacity(0.5),
                _ => theme.border,
            };
            div().flex_1().w(px(2.0)).rounded_full().bg(color)
        });
        h_flex()
            .gap_3()
            .items_stretch()
            .child(
                v_flex()
                    .flex_none()
                    .items_center()
                    .child(
                        h_flex()
                            .flex_none()
                            // Centered on the first line of the title.
                            .h(LINE)
                            .child(mark(step.status, pace, cx)),
                    )
                    .children(path),
            )
            .child(
                div()
                    .debug_selector(move || format!("step-{index}"))
                    .flex_1()
                    .min_w_0()
                    .when(index + 1 < count, |title| title.pb_2())
                    .when(is_active, |title| title.font_weight(FontWeight::MEDIUM))
                    .when(is_pending, |title| title.text_color(theme.muted_foreground))
                    .child(step.title.clone()),
            )
    });
    v_flex()
        .debug_selector(|| "sprint".into())
        .line_height(LINE)
        .w(px(440.0))
        .py_1()
        .max_w_full()
        .gap_3()
        .child(
            h_flex()
                .justify_between()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(tr!("sprint")))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(format!("{done}/{count}")),
                ),
        )
        .child(Progress {
            id,
            done: progress,
            color,
        })
        .child(v_flex().children(steps))
}

/// A bar that grows each time a step is done.
#[derive(IntoElement)]
struct Progress {
    id: ElementId,
    /// From 0 to 1.
    done: f32,
    color: Hsla,
}

impl RenderOnce for Progress {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let done = transition(self.id, self.done, Transition::new(GROWTH), window, cx);
        div()
            .h(px(6.0))
            .w_full()
            .rounded_full()
            .overflow_hidden()
            .bg(cx.theme().muted)
            .child(
                div()
                    .h_full()
                    .w(relative(done))
                    .rounded_full()
                    .bg(self.color),
            )
    }
}

/// Tells where a step stands.
fn mark(status: StepStatus, pace: Pace, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let icon = |name, color| Icon::new(name).small().text_color(color);
    match (status, pace) {
        (StepStatus::Done, _) => icon(IconName::CircleCheck, theme.success).into_any_element(),
        (StepStatus::Stopped, _) => icon(IconName::CircleX, theme.danger).into_any_element(),
        (StepStatus::Active, Pace::Working) => {
            let loader = icon(IconName::LoaderCircle, theme.ring);
            if cx.reduce_motion() {
                return loader.into_any_element();
            }
            let turn = Animation::new(TURN).repeat().with_max_fps(30.0);
            loader
                .with_animation("working", turn, |loader, time| {
                    loader.transform(Transformation::rotate(percentage(time)))
                })
                .into_any_element()
        }
        (StepStatus::Active, Pace::Waiting) => {
            icon(IconName::CircleAlert, theme.warning).into_any_element()
        }
        (StepStatus::Active, Pace::Still) => {
            icon(IconName::Pause, theme.muted_foreground).into_any_element()
        }
        // As large as the icons, which have a margin.
        (StepStatus::Pending, _) => div()
            .m(px(1.0))
            .size(px(12.0))
            .rounded_full()
            .border_1()
            .border_color(theme.muted_foreground)
            .into_any_element(),
    }
}
