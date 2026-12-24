use std::sync::Arc;

use chart::Chart;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, Image, ImageFormat, ImageSource, InteractiveElement, IntoElement,
    ParentElement, SharedString, StyleRefinement, Styled, Window, div, img, px,
};
use gpui_component::h_flex;
use gpui_component::text::markdown_ast::Node;
use gpui_component::text::{
    MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView, TextViewStyle,
};
use gpui_component::tooltip::Tooltip;

use super::file_card;
use crate::i18n::tr;
use crate::theme as colors;

/// Text of a message, written in Markdown.
///
/// An agent may repeat what it read on a web page, so nothing is loaded from the
/// network to show it: the address of an image could give away private data.
///
/// With `is_on_accent`, all its colors follow the one of the text around.
pub fn rich_text(
    id: ElementId,
    text: &str,
    is_on_accent: bool,
    cx: &App,
) -> impl IntoElement + use<> {
    let code = StyleRefinement::default().bg(colors::code(cx)).border_0();
    TextView::markdown(id, keep_lines(text))
        // Any style here would bring back the colors of the theme.
        .when(!is_on_accent, |view| {
            view.style(TextViewStyle::default().code_block(code.clone()))
                .inline_code_style(code)
        })
        .selectable(true)
        .markdown_extensions(
            MarkdownExtensions::default()
                .raw_html(false)
                .plugin(ImageNames)
                .plugin(Charts)
                .plugin(Files),
        )
        // Those that the plugin would miss.
        .image_source(|_| ImageSource::Custom(Arc::new(|_, _| None)))
        .link(|link, _| is_web(&link.url).then(|| link.clone()))
        // The text of a link may lie about its address.
        .link_tooltip(|url, window: &mut Window, cx| Tooltip::new(url.clone()).build(window, cx))
}

fn is_web(url: &str) -> bool {
    let url = url.to_lowercase();
    url.starts_with("https://") || url.starts_with("http://")
}

/// Shows the description of images instead of loading them.
struct ImageNames;

impl MarkdownPlugin for ImageNames {
    fn name(&self) -> &str {
        "image-name"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let name = match node {
            Node::Image(image) => &image.alt,
            Node::ImageReference(image) => &image.alt,
            _ => return None,
        };
        let text = match name.trim() {
            "" => "[image]".into(),
            name => tr!("image", name = name),
        };
        Some(MarkdownNode::new("image-name", ()).text(text))
    }
}

/// Draws charts instead of showing their data.
struct Charts;

impl MarkdownPlugin for Charts {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "chart"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Code(code) = node else {
            return None;
        };
        if code.lang.as_deref() != Some("chart") {
            return None;
        }
        let chart = Chart::parse(&code.value).ok()?;
        let image = Image::from_bytes(ImageFormat::Png, chart.png().ok()?);
        Some(MarkdownNode::new("chart", Arc::new(image)).text(chart.title))
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, _: &mut App) -> impl IntoElement {
        let image = node.data::<Arc<Image>>().cloned();
        // The image alone would take its own height once loaded.
        let frame = div()
            .debug_selector(|| "chart".into())
            .relative()
            .w_full()
            .aspect_ratio(chart::WIDTH / chart::HEIGHT)
            .children(image.map(|image| {
                img(image)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded(px(16.0))
            }));
        div().w(px(chart::WIDTH)).max_w_full().child(frame)
    }
}

/// Shows files to open instead of their path.
struct Files;

impl MarkdownPlugin for Files {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "file"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Code(code) = node else {
            return None;
        };
        if code.lang.as_deref() != Some("file") {
            return None;
        }
        let path = SharedString::from(chart::file(&code.value).ok()?.to_owned());
        Some(MarkdownNode::new("file", path.clone()).text(path))
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let path = node.data::<SharedString>().cloned();
        // As wide as its content.
        h_flex().children(path.map(|path| file_card(path, cx)))
    }
}

/// Markdown joins lines that follow each other, unlike a chat.
fn keep_lines(text: &str) -> SharedString {
    let mut kept = String::with_capacity(text.len());
    let mut fence = None;
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        kept.push_str(line);
        let start = line.trim_start();
        let mark = ["```", "~~~"]
            .into_iter()
            .find(|mark| start.starts_with(mark));
        match (fence, mark) {
            (None, Some(_)) => fence = mark,
            (Some(open), Some(mark)) if open == mark => fence = None,
            (None, None)
                if !line.trim().is_empty()
                    && lines.peek().is_some_and(|next| !next.trim().is_empty()) =>
            {
                kept.push_str("  ");
            }
            _ => {}
        }
        if lines.peek().is_some() {
            kept.push('\n');
        }
    }
    kept.into()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use gpui::http_client::{FakeHttpClient, Response};
    use gpui::{AnyElement, App, Context, Render, TestAppContext};

    use super::*;

    struct Shown(fn(&App) -> AnyElement);

    impl Render for Shown {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            (self.0)(cx)
        }
    }

    const IMAGES: &str = "![a](https://evil.test/1.png?secret)\n\n\
        [![b](https://evil.test/2.png)](https://evil.test)\n\n\
        ![c][ref] <img src=\"https://evil.test/3.png\">\n\n\
        <img src=\"https://evil.test/4.png\">\n\n\
        | t |\n| - |\n| ![d](https://evil.test/5.png) |\n\n\
        [ref]: https://evil.test/6.png";

    /// Number of requests sent to show something.
    fn requests(show: fn(&App) -> AnyElement, cx: &mut TestAppContext) -> usize {
        let count = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&count);
        cx.update(|cx| {
            gpui_component::init(cx);
            cx.set_http_client(FakeHttpClient::create(move |_| {
                counter.fetch_add(1, Ordering::Relaxed);
                async { Ok(Response::new(Default::default())) }
            }));
        });
        let (_, cx) = cx.add_window_view(|_, _| Shown(show));
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        count.load(Ordering::Relaxed)
    }

    #[gpui::test]
    fn showing_a_message_loads_nothing(cx: &mut TestAppContext) {
        let show = |cx: &App| rich_text("message".into(), IMAGES, false, cx).into_any_element();
        assert_eq!(requests(show, cx), 0);
    }

    /// Otherwise the test above would prove nothing.
    #[gpui::test]
    fn images_are_loaded_by_default(cx: &mut TestAppContext) {
        let show = |_: &App| TextView::markdown("message", IMAGES).into_any_element();
        assert!(requests(show, cx) > 0);
    }

    #[test]
    fn lines_are_kept_but_code_is_untouched() {
        assert_eq!(
            keep_lines("À la une :\n• a\n• b\n\nFin"),
            "À la une :  \n• a  \n• b\n\nFin"
        );
        let code = "```\na\nb\n```";
        assert_eq!(keep_lines(code), code);
        assert_eq!(keep_lines("```\na\n```\nb\nc"), "```\na\n```\nb  \nc");
    }

    #[test]
    fn only_web_links_can_be_opened() {
        assert!(is_web("https://blog.rust-lang.org") && is_web("HTTP://example.com"));
        assert!(!is_web("file:///etc/passwd") && !is_web("javascript:alert(1)"));
    }
}
