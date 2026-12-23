//! Colors of the whole app. Everything else reads them with `cx.theme()`, or here
//! for those that it lacks.

use gpui::{App, Hsla, rgb};
use gpui_component::{Theme, ThemeMode};

pub fn init(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);

    let theme = Theme::global_mut(cx);
    theme.background = rgb(0x18181b).into();
    theme.foreground = rgb(0xfafafa).into();
}

/// Behind the messages of the human.
pub fn human_message() -> Hsla {
    rgb(0x1e40af).into()
}
