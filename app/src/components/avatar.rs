use gpui::{App, FontWeight, IntoElement, ParentElement, Rems, SharedString, Styled, div};
use gpui_component::{ActiveTheme, h_flex};

use crate::theme::{self, Tint, scaled};

/// Of the avatars next to messages.
pub fn avatar_size() -> Rems {
    scaled(32.0)
}

/// Who a message is from.
#[derive(Clone)]
pub struct Author {
    pub name: SharedString,
    /// Among colleagues, `None` if it no longer is one.
    pub rank: Option<usize>,
}

/// The order in which they are given: the first colleagues are easily told apart, and red
/// looks like a problem.
const TINTS: [Tint; 6] = [
    Tint::Purple,
    Tint::Teal,
    Tint::Orange,
    Tint::Blue,
    Tint::Green,
    Tint::Red,
];

/// The first letter of a colleague, on a color of its own.
pub fn avatar(author: &Author, size: Rems, cx: &App) -> impl IntoElement + use<> {
    let color = match author.rank {
        Some(rank) => theme::tint(TINTS[rank % TINTS.len()], cx),
        None => cx.theme().muted_foreground,
    };
    h_flex()
        .flex_none()
        .size(size)
        .justify_center()
        .rounded_full()
        .bg(color)
        // As far from the tint as the background is.
        .text_color(cx.theme().background)
        .font_weight(FontWeight::BOLD)
        .child(div().text_size(size * 0.44).child(initial(&author.name)))
}

fn initial(name: &str) -> SharedString {
    let first = name.chars().find(|letter| letter.is_alphanumeric());
    first.map_or_else(
        || "?".into(),
        |letter| letter.to_uppercase().to_string().into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colleagues_are_told_apart_by_their_initial() {
        assert_eq!(initial("zoé"), "Z");
        assert_eq!(initial("« Élise »"), "É");
        assert_eq!(initial("🙂"), "?");
    }
}
