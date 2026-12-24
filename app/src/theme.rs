//! Colors of the whole app. Everything else reads them with `cx.theme()`, or here
//! for those that it lacks.

use gpui::{Anchor, App, Hsla, WindowAppearance, black, px, rgb, white};
use gpui_component::{Theme, ThemeMode};

const ACCENT: u32 = 0x2f5fe0;

pub fn init(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    // For what the system draws, such as the window buttons.
    cx.set_window_appearance(Some(WindowAppearance::Dark));
    Theme::update(cx, |theme| {
        let color = |hex: u32| -> Hsla { rgb(hex).into() };
        theme.font_size = px(15.0);
        theme.radius = px(8.0);

        theme.background = color(0x16181d);
        theme.foreground = color(0xf3f4f6);
        theme.muted = color(0x23262d);
        theme.muted_foreground = color(0xa3a9b6);
        theme.border = color(0x30343d);
        theme.input = color(0x434955);
        theme.ring = color(0x5b84f5);
        theme.popover = color(0x1f2228);
        theme.list_hover = color(0x1e2127);

        theme.sidebar = color(0x0c0d10);
        theme.sidebar_border = color(0x262930);
        theme.sidebar_foreground = color(0xc3c8d2);
        theme.sidebar_accent = color(0x262a33);
        theme.sidebar_accent_foreground = color(0xffffff);

        theme.primary = color(ACCENT);
        theme.primary_hover = color(0x3f6eec);
        theme.primary_active = color(0x2650c4);
        theme.primary_foreground = white();
        theme.button_primary = theme.primary;
        theme.button_primary_hover = theme.primary_hover;
        theme.button_primary_active = theme.primary_active;
        theme.button_primary_foreground = theme.primary_foreground;
        theme.link = color(0x8fb0ff);

        // Behind dialogs.
        theme.overlay = black().opacity(0.65);
        // Neither over the buttons of the header nor over the text field.
        theme.notification.placement = Anchor::TopCenter;
    });
}

/// Tells kinds of things apart at a glance.
#[derive(Debug, Clone, Copy)]
pub enum Tint {
    Red,
    Orange,
    Green,
    Teal,
    Blue,
    Purple,
}

pub fn tint(tint: Tint) -> Hsla {
    let color = match tint {
        Tint::Red => 0xf87171,
        Tint::Orange => 0xfbab5c,
        Tint::Green => 0x4ec98a,
        Tint::Teal => 0x45c8c0,
        Tint::Blue => 0x7ba2ff,
        Tint::Purple => 0xb79af7,
    };
    rgb(color).into()
}

/// Behind the messages of the human.
pub fn human_message() -> Hsla {
    rgb(ACCENT).into()
}

/// Behind the messages of colleagues.
pub fn colleague_message() -> Hsla {
    rgb(0x23262d).into()
}

/// Behind code and raw text, whatever is around.
pub fn code() -> Hsla {
    black().opacity(0.35)
}

/// Behind the text field of a channel.
pub fn field() -> Hsla {
    rgb(0x1c1f25).into()
}
