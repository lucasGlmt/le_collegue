//! The themes that the app comes with.

use std::rc::Rc;

use gpui::{Hsla, Rgba, black, rgb, white};
use gpui_component::{Theme, ThemeConfig, ThemeMode, ThemeSet};

use super::palette::{self, Palette};
use crate::i18n::tr;

/// From <https://github.com/longbridge/gpui-component/tree/main/themes> (Apache 2.0),
/// after <https://catppuccin.com> (MIT).
const CATPPUCCIN: &str = include_str!("../../themes/catppuccin.json");

/// Least contrast of texts, and of icons, for them to be seen by all: those of the WCAG.
pub const TEXT: f32 = 4.5;
pub const ICON: f32 = 3.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeId {
    #[default]
    ClassicDark,
    ClassicWhite,
    CatppuccinLatte,
    CatppuccinFrappe,
    CatppuccinMacchiato,
    CatppuccinMocha,
    Nord,
    Dracula,
    Alucard,
    AyuLight,
    AyuMirage,
    AyuDark,
}

impl ThemeId {
    pub const ALL: [Self; 12] = [
        Self::ClassicDark,
        Self::ClassicWhite,
        Self::CatppuccinLatte,
        Self::CatppuccinFrappe,
        Self::CatppuccinMacchiato,
        Self::CatppuccinMocha,
        Self::Nord,
        Self::Dracula,
        Self::Alucard,
        Self::AyuLight,
        Self::AyuMirage,
        Self::AyuDark,
    ];

    /// As in the settings: it must never change.
    pub fn id(self) -> &'static str {
        match self {
            Self::ClassicDark => "classic_dark",
            Self::ClassicWhite => "classic_white",
            Self::CatppuccinLatte => "catppuccin_latte",
            Self::CatppuccinFrappe => "catppuccin_frappe",
            Self::CatppuccinMacchiato => "catppuccin_macchiato",
            Self::CatppuccinMocha => "catppuccin_mocha",
            Self::Nord => "nord",
            Self::Dracula => "dracula",
            Self::Alucard => "dracula_alucard",
            Self::AyuLight => "ayu_light",
            Self::AyuMirage => "ayu_mirage",
            Self::AyuDark => "ayu_dark",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.id() == id)
    }

    pub fn name(self) -> String {
        match self {
            Self::ClassicDark => tr!("theme-classic-dark"),
            Self::ClassicWhite => tr!("theme-classic-white"),
            Self::CatppuccinLatte => tr!("theme-catppuccin-latte"),
            Self::CatppuccinFrappe => tr!("theme-catppuccin-frappe"),
            Self::CatppuccinMacchiato => tr!("theme-catppuccin-macchiato"),
            Self::CatppuccinMocha => tr!("theme-catppuccin-mocha"),
            Self::Nord => tr!("theme-nord"),
            Self::Dracula => tr!("theme-dracula"),
            Self::Alucard => tr!("theme-dracula-alucard"),
            Self::AyuLight => tr!("theme-ayu-light"),
            Self::AyuMirage => tr!("theme-ayu-mirage"),
            Self::AyuDark => tr!("theme-ayu-dark"),
        }
    }

    /// Its position in the file of Catppuccin.
    fn flavor(self) -> Option<usize> {
        match self {
            Self::CatppuccinLatte => Some(0),
            Self::CatppuccinFrappe => Some(1),
            Self::CatppuccinMacchiato => Some(2),
            Self::CatppuccinMocha => Some(3),
            _ => None,
        }
    }

    fn palette(self) -> Option<&'static Palette> {
        match self {
            Self::Nord => Some(&palette::NORD),
            Self::Dracula => Some(&palette::DRACULA),
            Self::Alucard => Some(&palette::ALUCARD),
            Self::AyuLight => Some(&palette::AYU_LIGHT),
            Self::AyuMirage => Some(&palette::AYU_MIRAGE),
            Self::AyuDark => Some(&palette::AYU_DARK),
            _ => None,
        }
    }

    pub fn is_dark(self) -> bool {
        !matches!(
            self,
            Self::ClassicWhite | Self::CatppuccinLatte | Self::Alucard | Self::AyuLight
        )
    }

    /// Gives its colors to `theme`, with another accent if there is one.
    pub(super) fn paint(self, theme: &mut Theme, accent: Option<u32>) {
        let mut config = ThemeConfig::default();
        config.mode = match self.is_dark() {
            true => ThemeMode::Dark,
            false => ThemeMode::Light,
        };
        if let Some(flavor) = self.flavor() {
            let mut set: ThemeSet =
                serde_json::from_str(CATPPUCCIN).expect("this file comes with the app");
            config = set.themes.swap_remove(flavor);
        } else if let Some(palette) = self.palette() {
            config = palette.config(config.mode);
        }
        theme.apply_config(&Rc::new(config));
        match self {
            Self::ClassicDark => paint_dark(theme),
            Self::ClassicWhite => paint_white(theme),
            _ => paint_others(theme),
        }
        if let Some(accent) = accent {
            paint_accent(theme, rgb(accent).into());
        }

        theme.button_primary = theme.primary;
        theme.button_primary_hover = theme.primary_hover;
        theme.button_primary_active = theme.primary_active;
        theme.button_primary_foreground = theme.primary_foreground;
        // Behind dialogs.
        theme.overlay = black().opacity(if self.is_dark() { 0.65 } else { 0.35 });
        // Otherwise the backgrounds of `apply_config` would win.
        theme.tokens = (&theme.colors).into();
    }
}

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn paint_dark(theme: &mut Theme) {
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

    theme.primary = color(0x2f5fe0);
    theme.primary_hover = color(0x3f6eec);
    theme.primary_active = color(0x2650c4);
    theme.primary_foreground = white();
    theme.link = color(0x8fb0ff);

    theme.red = color(0xf87171);
    theme.yellow = color(0xfbab5c);
    theme.green = color(0x4ec98a);
    theme.cyan = color(0x45c8c0);
    theme.blue = color(0x7ba2ff);
    theme.magenta = color(0xb79af7);
}

fn paint_white(theme: &mut Theme) {
    theme.background = color(0xffffff);
    theme.foreground = color(0x16181d);
    theme.muted = color(0xf0f1f4);
    theme.muted_foreground = color(0x5b6270);
    theme.border = color(0xdfe2e8);
    theme.input = color(0xc3c8d2);
    theme.ring = color(0x2f5fe0);
    theme.popover = color(0xffffff);
    theme.list_hover = color(0xf3f4f7);

    theme.sidebar = color(0xf3f4f6);
    theme.sidebar_border = color(0xe0e3e9);
    theme.sidebar_foreground = color(0x3c424e);
    theme.sidebar_accent = color(0xe0e4ec);
    theme.sidebar_accent_foreground = color(0x16181d);

    theme.primary = color(0x2f5fe0);
    theme.primary_hover = color(0x2650c4);
    theme.primary_active = color(0x1f44a8);
    theme.primary_foreground = white();
    theme.link = color(0x2450c8);

    theme.red = color(0xd92d3a);
    theme.yellow = color(0xc2630a);
    theme.green = color(0x15803d);
    theme.cyan = color(0x0e8074);
    theme.blue = color(0x2f5fe0);
    theme.magenta = color(0x7c3aed);
}

/// They have their colors, but some texts are too pale, and the sidebar has none.
fn paint_others(theme: &mut Theme) {
    theme.sidebar = theme.title_bar;
    theme.sidebar_border = theme.title_bar_border;
    theme.sidebar_foreground = theme.foreground;
    theme.sidebar_accent = theme.accent;
    theme.sidebar_accent_foreground = legible(theme.foreground, theme.accent, TEXT);

    theme.muted_foreground = legible_on_all(theme.muted_foreground, theme, TEXT);
    theme.link = legible_on_all(theme.primary, theme, TEXT);
    theme.primary_foreground = legible(theme.primary_foreground, theme.primary, TEXT);
    theme.primary_active = theme.primary;
    theme.red = legible_on_all(theme.red, theme, ICON);
    theme.yellow = legible_on_all(theme.yellow, theme, ICON);
    theme.green = legible_on_all(theme.green, theme, ICON);
    theme.cyan = legible_on_all(theme.cyan, theme, ICON);
    theme.blue = legible_on_all(theme.blue, theme, ICON);
    theme.magenta = legible_on_all(theme.magenta, theme, ICON);
}

fn paint_accent(theme: &mut Theme, accent: Hsla) {
    let away = if theme.mode.is_dark() {
        white()
    } else {
        black()
    };
    theme.primary = accent;
    theme.primary_hover = mix(accent, away, 0.1);
    theme.primary_active = mix(accent, black(), 0.15);
    // White is what is expected on a color: black only where it can't be read.
    let is_white = contrast(white(), accent) >= ICON;
    theme.primary_foreground = if is_white { white() } else { black() };
    theme.link = legible_on_all(accent, theme, TEXT);
    theme.ring = legible_on_all(accent, theme, ICON);
    theme.list_active = accent.opacity(0.16);
}

/// The closest color that is seen on the backgrounds of texts.
fn legible_on_all(color: Hsla, theme: &Theme, least: f32) -> Hsla {
    let color = legible(color, theme.background, least);
    legible(color, theme.muted, least)
}

/// Moves a color away from the one behind it until it is seen.
fn legible(color: Hsla, behind: Hsla, least: f32) -> Hsla {
    let away = if contrast(white(), behind) > contrast(black(), behind) {
        white()
    } else {
        black()
    };
    #[allow(clippy::cast_precision_loss)] // At most 20.
    let steps = (0..=20).map(|step| mix(color, away, step as f32 / 20.0));
    let mut seen = steps.filter(|color| contrast(*color, behind) >= least);
    seen.next().unwrap_or(away)
}

fn mix(color: Hsla, other: Hsla, share: f32) -> Hsla {
    let (color, other) = (Rgba::from(color), Rgba::from(other));
    let mix = |a: f32, b: f32| a + (b - a) * share;
    Rgba {
        r: mix(color.r, other.r),
        g: mix(color.g, other.g),
        b: mix(color.b, other.b),
        a: 1.0,
    }
    .into()
}

/// From 1 for the same color to 21 for black on white.
pub(super) fn contrast(a: Hsla, b: Hsla) -> f32 {
    let light = |color: Hsla| {
        let color = Rgba::from(color);
        let [r, g, b] = [color.r, color.g, color.b].map(|part| {
            if part <= 0.040_45 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{ACCENTS, Tint, human_message_of, request_of, tint_of, to_hex};

    #[track_caller]
    fn check(theme: &Theme, what: &str, color: Hsla, behind: Hsla, least: f32) {
        let contrast = contrast(color, behind);
        let name = theme.background;
        // Colors are rounded.
        assert!(contrast >= least - 0.02, "{what} on {name:?}: {contrast}");
    }

    #[gpui::test]
    fn all_themes_can_be_read(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        for id in ThemeId::ALL {
            assert_eq!(ThemeId::parse(id.id()), Some(id));
            for accent in [None].into_iter().chain(ACCENTS.map(Some)) {
                let mut theme = Theme::default();
                id.paint(&mut theme, accent);
                assert_eq!(theme.is_dark(), id.is_dark());
                let theme = &theme;
                for behind in [theme.background, theme.muted, theme.popover] {
                    check(theme, "text", theme.foreground, behind, TEXT);
                    check(theme, "muted", theme.muted_foreground, behind, TEXT);
                }
                for behind in [human_message_of(theme), request_of(theme)] {
                    check(theme, "message", theme.foreground, behind, TEXT);
                }
                for behind in [theme.background, theme.muted] {
                    check(theme, "link", theme.link, behind, TEXT);
                }
                for tint in Tint::ALL {
                    check(theme, "icon", tint_of(theme, tint), theme.background, ICON);
                }
                let least = if accent.is_some() { ICON } else { TEXT };
                check(
                    theme,
                    "button",
                    theme.primary_foreground,
                    theme.primary,
                    least,
                );
                let side = theme.sidebar_foreground;
                check(theme, "sidebar", side, theme.sidebar, TEXT);
                let active = theme.sidebar_accent_foreground;
                check(theme, "active", active, theme.sidebar_accent, TEXT);
            }
        }
    }

    #[gpui::test]
    fn palettes_give_their_colors(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        for id in ThemeId::ALL {
            let Some(palette) = id.palette() else {
                continue;
            };
            let mut theme = Theme::default();
            id.paint(&mut theme, None);
            let shown = [
                (theme.background, palette.background),
                (theme.sidebar, palette.sidebar),
                (theme.popover, palette.popover),
                (theme.muted, palette.message),
                (theme.sidebar_accent, palette.hover),
                (theme.border, palette.border),
                (theme.input, palette.field),
                (theme.foreground, palette.text),
                (theme.primary, palette.accent),
            ];
            for (color, expected) in shown {
                assert_eq!(to_hex(color), expected, "{}", id.id());
            }
        }
    }
}
