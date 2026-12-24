use std::time::Duration;

use gpui::{
    Animation, AnimationExt, App, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, div, px,
};
use gpui_component::{ActiveTheme, h_flex};

use super::{Author, appear, avatar, avatar_size};
use crate::theme::scaled;

const PERIOD: Duration = Duration::from_millis(1400);

/// Most avatars shown at once.
const MAX_AVATARS: usize = 3;

/// Dots that move next to the colleagues who prepare their reply. They are only named if
/// `is_named`, as this may be obvious.
pub fn replying(authors: &[Author], is_named: bool, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let color = theme.muted_foreground;
    let dot = move |index: usize| {
        // Each one a bit after the previous one.
        let delay = f32::from(u8::try_from(index).unwrap_or(0)) * 0.12;
        let wave = Animation::new(PERIOD).repeat().with_max_fps(30.0);
        div().size(px(7.0)).rounded_full().bg(color).with_animation(
            ("dot", index),
            wave,
            move |dot, time| {
                let height = height((time - delay).rem_euclid(1.0));
                dot.relative()
                    .top(px(-5.0 * height))
                    .opacity(0.35 + 0.65 * height)
            },
        )
    };
    let behind = theme.background;
    let avatars = authors
        .iter()
        .take(MAX_AVATARS)
        .enumerate()
        .map(|(index, author)| {
            div()
                // Each one over the previous one, with a gap around.
                .ml(if index == 0 { px(0.0) } else { px(-10.0) })
                .p(px(2.0))
                .m(px(-2.0))
                .rounded_full()
                .bg(behind)
                .child(avatar(author, avatar_size(), cx))
        });
    let avatars: Vec<_> = avatars.collect();
    let names = is_named.then(|| {
        let names: Vec<_> = authors.iter().map(|author| author.name.as_ref()).collect();
        div()
            .min_w_0()
            .truncate()
            .text_sm()
            .text_color(color)
            .child(SharedString::from(names.join(", ")))
    });
    appear(
        "replying",
        h_flex()
            .debug_selector(|| "replying".into())
            .flex_none()
            .gap_3()
            .child(h_flex().flex_none().children(avatars))
            .children(names)
            .child(
                h_flex()
                    .flex_none()
                    .h(scaled(24.0))
                    .gap(px(5.0))
                    .children((0..3).map(dot)),
            ),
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
