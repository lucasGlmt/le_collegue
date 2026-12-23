//! Colors of the whole app. Everything else reads them with `cx.theme()`.

use gpui::{App, rgb};
use gpui_component::{Theme, ThemeMode};

pub fn init(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);

    let theme = Theme::global_mut(cx);
    theme.background = rgb(0x18181b).into();
    theme.foreground = rgb(0xfafafa).into();
}
