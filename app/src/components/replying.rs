use std::time::Duration;

use gpui::{
    Animation, AnimationExt, App, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, div, px,
};
use gpui_component::{ActiveTheme, h_flex, v_flex};

use crate::theme as colors;

const PERIOD: Duration = Duration::from_millis(1200);

/// A bubble whose dots move while a colleague prepares its reply. `names` tells whose,
/// if this is not obvious.
pub fn replying(names: Option<SharedString>, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let color = theme.muted_foreground;
    let is_still = cx.reduce_motion();
    let dot = move |index: usize| {
        let dot = div().size(px(6.0)).rounded_full().bg(color);
        if is_still {
            return dot.into_any_element();
        }
        // Each one a bit after the previous one.
        let delay = f32::from(u8::try_from(index).unwrap_or(0)) * 0.15;
        dot.with_animation(
            ("dot", index),
            Animation::new(PERIOD).repeat().with_max_fps(30.0),
            move |dot, time| {
                let height = height((time - delay).rem_euclid(1.0));
                dot.relative()
                    .top(px(-4.0 * height))
                    .opacity(0.4 + 0.6 * height)
            },
        )
        .into_any_element()
    };
    v_flex()
        .flex_none()
        .items_start()
        .gap_1()
        .children(names.map(|names| div().px_1().text_xs().text_color(color).child(names)))
        .child(
            h_flex()
                .debug_selector(|| "replying".into())
                .gap(px(5.0))
                .px_3()
                .py(px(12.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(theme.border)
                .bg(colors::colleague_message(cx))
                .children((0..3).map(dot)),
        )
}

/// How high a dot is, from 0 to 1: it jumps, then waits for the others.
fn height(time: f32) -> f32 {
    const JUMP: f32 = 0.4;
    if time < JUMP {
        (time / JUMP * std::f32::consts::PI).sin()
    } else {
        0.0
    }
}
