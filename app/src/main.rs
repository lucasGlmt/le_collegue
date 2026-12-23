//! The desktop app. See the README for how it is organised.

mod app_view;
mod cap_form;
mod colleague_form;
mod components;
mod labels;
mod memory_dialog;
mod mission_form;
mod route;
mod screens;
mod state;
mod theme;

use std::process::ExitCode;
use std::sync::Arc;

use client::{Api, Demo, Http};
use gpui::{
    App, AppContext, Bounds, QuitMode, TaskExt, TitlebarOptions, WindowBounds, WindowOptions,
    point, px, size,
};
use gpui_component::{Root, TitleBar};

use app_view::AppView;
use state::Live;

fn main() -> ExitCode {
    match connect() {
        Ok(api) => {
            run(api);
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Erreur : {error}");
            ExitCode::FAILURE
        }
    }
}

/// The API of the settings, on this machine unless `API_URL` is set, or a made-up one with `--demo`.
fn connect() -> Result<Arc<dyn Api>, Box<dyn std::error::Error>> {
    match std::env::args().nth(1).as_deref() {
        Some("--demo") => return Ok(Arc::new(Demo::new())),
        Some(other) => return Err(format!("argument inconnu : {other}").into()),
        None => {}
    }

    match dotenvy::dotenv() {
        Err(error) if !error.not_found() => return Err(error.into()),
        _ => {}
    }
    let variable = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    let address = variable("API_URL")
        .or_else(|| variable("API_ADDRESS"))
        .unwrap_or_else(|| "127.0.0.1:3000".into());
    let token =
        variable("API_TOKEN").ok_or("API_TOKEN manque dans .env (ou lance l'app avec --demo)")?;
    Ok(Arc::new(Http::new(&address, &token)?))
}

fn run(api: Arc<dyn Api>) {
    gpui_platform::application()
        .with_assets(gpui_kit_assets::AllAssets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            gpui_component::init(cx);
            theme::init(cx);

            let bounds = Bounds::centered(None, size(px(1100.0), px(750.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(720.0), px(480.0))),
                    // Drawn by `top_bar`, but the system still names the window.
                    titlebar: Some(TitlebarOptions {
                        title: Some("Le Collègue".into()),
                        traffic_light_position: Some(point(px(18.0), px(21.0))),
                        ..TitleBar::title_bar_options()
                    }),
                    ..TitleBar::window_options()
                },
                |window, cx| {
                    let live = cx.new(|cx| Live::new(Arc::clone(&api), cx));
                    let view = cx.new(|cx| AppView::new(api, live, window, cx));
                    cx.new(|cx| Root::new(view, window, cx))
                },
            )
            .detach_and_log_err(cx);

            cx.activate(true);
        });
}
