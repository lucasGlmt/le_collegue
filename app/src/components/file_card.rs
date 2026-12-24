use std::rc::Rc;

use gpui::{
    App, Global, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use gpui_component::{ActiveTheme, h_flex};

use super::file_icon;

type Open = dyn Fn(&str, &mut Window, &mut App);

/// What to do with the path of a file that the human clicks on.
pub struct FileOpener(pub Rc<Open>);

impl Global for FileOpener {}

/// A file given in a message, to open it.
pub fn file_card(path: SharedString, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let highlight = theme.accent;
    let name = SharedString::from(chart::file_name(&path).to_owned());
    h_flex()
        .id(path.clone())
        .debug_selector(|| "file".into())
        .max_w_full()
        .gap_2()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        // Also in the messages of the human, which have another color.
        .bg(theme.background)
        .text_color(theme.foreground)
        .cursor_pointer()
        .hover(move |style| style.bg(highlight))
        .on_click(move |_, window, cx| {
            if let Some(FileOpener(open)) = cx.try_global() {
                let open = Rc::clone(open);
                open(&path, window, cx);
            }
        })
        .child(file_icon(&name, px(18.0), cx))
        .child(div().min_w_0().truncate().child(name))
}
