//! Colors and fonts of the whole app. Everything else reads them with `cx.theme()`, or
//! here for those that it lacks.

mod appearance;
mod palette;
mod themes;

use std::path::PathBuf;

use gpui::{Anchor, App, Global, Hsla, Rems, Rgba, WindowAppearance, black, px, rems, white};
use gpui_component::{ActiveTheme, Theme};

pub use appearance::{Appearance, DEFAULT_SIZE, SIZES, color_code, parse_color};
pub use themes::ThemeId;
use themes::{TEXT, contrast};

use crate::storage;

/// The font of the system, whatever it is.
const SYSTEM_FONT: &str = ".SystemUIFont";

/// Suggested instead of the accent of the theme.
pub const ACCENTS: [u32; 7] = [
    0x2f5fe0, 0x7c3aed, 0xdb2777, 0xdc2626, 0xc2410c, 0x15803d, 0x0f766e,
];

/// What the human chose.
struct Current {
    appearance: Appearance,
    /// Where it is kept. `None` if it is not.
    file: Option<PathBuf>,
}

impl Global for Current {}

/// Shows the app as the human chose. This is only read and kept if `is_remembered`.
pub fn init(is_remembered: bool, cx: &mut App) {
    let file = storage::file("appearance.json").filter(|_| is_remembered);
    let appearance = file.as_ref().map(appearance::load).unwrap_or_default();
    cx.set_global(Current { appearance, file });
    apply(cx);
}

/// What is chosen now.
pub fn appearance(cx: &App) -> Appearance {
    let current = cx.try_global::<Current>();
    current.map(|it| it.appearance.clone()).unwrap_or_default()
}

/// Changes how the app looks, at once.
///
/// # Errors
///
/// If this could not be kept for the next time.
pub fn change(edit: impl FnOnce(&mut Appearance), cx: &mut App) -> std::io::Result<()> {
    let mut appearance = appearance(cx);
    edit(&mut appearance);
    let file = cx.try_global::<Current>().and_then(|it| it.file.clone());
    let saved = match &file {
        Some(file) => appearance::save(file, &appearance),
        None => Ok(()),
    };
    cx.set_global(Current { appearance, file });
    apply(cx);
    saved
}

fn apply(cx: &mut App) {
    let appearance = appearance(cx);
    let font = appearance.font().filter(|font| is_installed(font, cx));
    let font = font.unwrap_or(SYSTEM_FONT).to_owned();
    let id = appearance.theme();
    // For what the system draws, such as the window buttons.
    cx.set_window_appearance(Some(match id.is_dark() {
        true => WindowAppearance::Dark,
        false => WindowAppearance::Light,
    }));
    Theme::update(cx, |theme| {
        id.paint(theme, appearance.accent());
        theme.font_family = font.into();
        theme.font_size = px(appearance.font_size());
        theme.mono_font_size = theme.font_size * (13.0 / DEFAULT_SIZE);
        theme.radius = px(8.0);
        // Neither over the buttons of the header nor over the text field.
        theme.notification.placement = Anchor::TopCenter;
    });
}

fn installed(cx: &App) -> Vec<String> {
    if cfg!(test) {
        // Tests draw without any font.
        return vec!["Menlo".into(), "Inter".into(), ".Hidden".into()];
    }
    cx.text_system().all_font_names()
}

/// The fonts of this computer, by name.
pub fn fonts(cx: &App) -> Vec<String> {
    let mut fonts = installed(cx);
    // Those of the system itself start with a dot.
    fonts.retain(|font| !font.starts_with('.'));
    fonts.sort_by_cached_key(|font| font.to_lowercase());
    fonts.dedup();
    fonts
}

/// Otherwise the font of the system is used.
pub fn is_installed(font: &str, cx: &App) -> bool {
    installed(cx).iter().any(|it| it == font)
}

/// A few colors of a theme, to recognize it.
pub struct Preview {
    pub id: ThemeId,
    pub background: Hsla,
    pub sidebar: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub message: Hsla,
    pub accent: Hsla,
}

pub fn previews() -> [Preview; 12] {
    ThemeId::ALL.map(|id| {
        let mut theme = Theme::default();
        id.paint(&mut theme, None);
        Preview {
            id,
            background: theme.background,
            sidebar: theme.sidebar,
            border: theme.border,
            text: theme.muted_foreground,
            message: theme.muted,
            accent: theme.primary,
        }
    })
}

/// As in `rgb`: the closest one, as colors are kept in another form.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // From 0 to 255.
pub fn to_hex(color: Hsla) -> u32 {
    let color = Rgba::from(color);
    let parts = [color.r, color.g, color.b].map(|part| (part * 255.0).round() as u32);
    parts.into_iter().fold(0, |all, part| all << 8 | part)
}

/// A length in pixels for the default font, which follows its size.
pub fn scaled(pixels: f32) -> Rems {
    rems(pixels / DEFAULT_SIZE)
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

impl Tint {
    #[cfg(test)]
    pub const ALL: [Self; 6] = [
        Self::Red,
        Self::Orange,
        Self::Green,
        Self::Teal,
        Self::Blue,
        Self::Purple,
    ];
}

pub fn tint(tint: Tint, cx: &App) -> Hsla {
    tint_of(cx.theme(), tint)
}

fn tint_of(theme: &Theme, tint: Tint) -> Hsla {
    match tint {
        Tint::Red => theme.red,
        Tint::Orange => theme.yellow,
        Tint::Green => theme.green,
        Tint::Teal => theme.cyan,
        Tint::Blue => theme.blue,
        Tint::Purple => theme.magenta,
    }
}

/// Behind the messages of colleagues.
pub fn colleague_message(cx: &App) -> Hsla {
    cx.theme().muted
}

/// Behind the messages of the human.
pub fn human_message(cx: &App) -> Hsla {
    human_message_of(cx.theme())
}

fn human_message_of(theme: &Theme) -> Hsla {
    let most = if theme.is_dark() { 0.32 } else { 0.14 };
    let tinted = |share: f32| theme.background.blend(theme.primary.opacity(share));
    // Less of a bright accent, for the text to be read.
    let mut shares = [1.0, 0.85, 0.7, 0.55, 0.4]
        .map(|part| tinted(most * part))
        .into_iter();
    let seen = shares.find(|color| contrast(theme.foreground, *color) >= TEXT);
    seen.unwrap_or(theme.background)
}

/// Behind what needs an answer of the human.
pub fn request(cx: &App) -> Hsla {
    request_of(cx.theme())
}

fn request_of(theme: &Theme) -> Hsla {
    theme.background.blend(theme.warning.opacity(0.1))
}

/// Behind code and raw text, whatever is around.
pub fn code(cx: &App) -> Hsla {
    let is_dark = cx.theme().is_dark();
    black().opacity(if is_dark { 0.35 } else { 0.07 })
}

/// Behind the text field of a channel.
pub fn field(cx: &App) -> Hsla {
    let theme = cx.theme();
    match theme.is_dark() {
        true => theme.background.blend(theme.foreground.opacity(0.03)),
        false => theme.background.blend(white().opacity(0.5)),
    }
}
