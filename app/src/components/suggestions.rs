use std::ops::Range;

use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, deferred, div, px, relative,
};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName;

use crate::theme::{self, Tint};

/// Most names suggested at once.
const MAX_NAMES: usize = 6;

/// What a name in a message refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reference {
    Colleague,
    Project,
}

impl Reference {
    /// What is written before the name.
    pub fn sign(self) -> char {
        match self {
            Self::Colleague => '@',
            Self::Project => '/',
        }
    }
}

/// A name that is being written in a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typing {
    pub reference: Reference,
    /// Where it is, sign included.
    pub range: Range<usize>,
    /// Its first letters.
    start: String,
}

impl Typing {
    /// Finds it just before the cursor.
    pub fn find(text: &str, cursor: usize) -> Option<Self> {
        let before = text.get(..cursor)?;
        let (at, sign) = before.rmatch_indices(['@', '/']).next()?;
        // Otherwise it is an address or a path.
        let is_first = before[..at]
            .chars()
            .next_back()
            .is_none_or(|previous| previous.is_whitespace() || "(«\"'".contains(previous));
        let start = &before[at + 1..];
        if !is_first || start.contains('\n') {
            return None;
        }
        Some(Self {
            reference: match sign {
                "@" => Reference::Colleague,
                _ => Reference::Project,
            },
            range: at..cursor,
            start: start.to_lowercase(),
        })
    }

    /// Those that it can be: a word of theirs starts the same. There are none once it is
    /// fully written.
    pub fn suggest<'a>(&self, names: impl Iterator<Item = &'a str>) -> Vec<String> {
        let names = names.filter(|name| {
            let name = name.to_lowercase();
            let mut words = name.match_indices(' ').map(|(space, _)| &name[space + 1..]);
            name.starts_with(&self.start) || words.any(|rest| rest.starts_with(&self.start))
        });
        let names: Vec<String> = names.take(MAX_NAMES).map(str::to_owned).collect();
        match &names[..] {
            [name] if name.to_lowercase() == self.start => Vec::new(),
            _ => names,
        }
    }
}

/// Names to choose from, above the element that holds this.
pub fn suggestions<F: Fn(&str, &mut Window, &mut App) + Clone + 'static>(
    reference: Reference,
    names: &[String],
    selected: usize,
    choose: F,
    cx: &App,
) -> impl IntoElement + use<F> {
    let theme = cx.theme();
    let (icon, color) = match reference {
        Reference::Colleague => (IconName::CircleUser, theme.muted_foreground),
        Reference::Project => (IconName::FolderKanban, theme::tint(Tint::Blue, cx)),
    };
    let hover = theme.list_hover;
    let rows = names.iter().enumerate().map(|(index, name)| {
        let row = h_flex()
            .id(("suggestion", index))
            .debug_selector(move || format!("suggestion-{index}"))
            .h(theme::scaled(34.0))
            .px_2()
            .gap_2()
            .rounded_md()
            .cursor_pointer()
            .child(Icon::new(icon).small().flex_none().text_color(color))
            .child(div().min_w_0().truncate().child(name.clone()))
            .on_click({
                let (name, choose) = (name.clone(), choose.clone());
                move |_, window, cx| choose(&name, window, cx)
            });
        match index == selected {
            true => row.bg(theme.list_active),
            false => row.hover(move |style| style.bg(hover)),
        }
    });
    let rows: Vec<_> = rows.collect();
    deferred(
        v_flex()
            .absolute()
            .left_0()
            .bottom(relative(1.0))
            .mb_2()
            .w(px(320.0))
            .p_1()
            .occlude()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow_lg()
            .children(rows),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suggested(text: &str) -> Option<(Range<usize>, Vec<String>)> {
        let names = ["Bilan des ventes", "Carte", "Zoé"].into_iter();
        let typing = Typing::find(text, text.len())?;
        let suggested = typing.suggest(names);
        (!suggested.is_empty()).then_some((typing.range, suggested))
    }

    #[test]
    fn names_are_suggested_while_they_are_written() {
        let one = |range, name: &str| Some((range, vec![name.to_owned()]));
        assert_eq!(suggested("/").unwrap().1.len(), 3);
        assert_eq!(suggested("Où en est /bil"), one(11..15, "Bilan des ventes"));
        assert_eq!(suggested("/bilan des v"), one(0..12, "Bilan des ventes"));
        assert_eq!(suggested("/ventes"), one(0..7, "Bilan des ventes"));
        assert_eq!(suggested("(@zo"), one(1..4, "Zoé"));
        for text in [
            "", "Bilan", "/x", "et/ou", "a@zo", "/carte", "/Carte ", "/\nc",
        ] {
            assert_eq!(suggested(text), None, "{text}");
        }
    }
}
