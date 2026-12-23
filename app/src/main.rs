mod view;

use gpui::{
    px, size, App, AppContext, Bounds, QuitMode, TaskExt, TitlebarOptions, WindowBounds,
    WindowOptions,
};

use view::AppView;

fn main() {
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1100.0), px(750.0)), cx);

            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Le Collègue".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| AppView::new()),
            )
            .detach_and_log_err(cx);

            cx.activate(true);
        });
}
