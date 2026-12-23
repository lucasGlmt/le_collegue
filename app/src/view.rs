use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, div, rgb};

pub struct AppView;

impl AppView {
    pub fn new() -> Self {
        Self
    }
}

impl Render for AppView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .bg(rgb(0x18181b))
            .text_color(rgb(0xfafafa))
            .child(div().text_3xl().child("Le Collègue"))
    }
}
