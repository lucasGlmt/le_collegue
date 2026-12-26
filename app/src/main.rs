//! The desktop app. See the README for how it is organised.

// Without a console next to the window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod account_form;
mod app_view;
mod blocked_form;
mod budget_form;
mod cap_form;
mod colleague_form;
mod components;
mod computer;
mod file_form;
mod file_viewer;
mod i18n;
mod labels;
mod login_form;
mod memory_dialog;
mod mission_form;
mod palette;
mod plugin_form;
mod route;
mod screens;
mod shell;
mod site;
mod state;
mod storage;
mod theme;
mod tools_form;

use std::process::ExitCode;
use std::sync::Arc;

use client::Demo;
use gpui::{
    App, AppContext, Bounds, QuitMode, TaskExt, TitlebarOptions, WindowBounds, WindowOptions,
    point, px, size,
};
use gpui_component::{Root, TitleBar};

use i18n::{APP_NAME, tr};
use shell::{Shell, Start};
use state::{Credentials, connect, releases};

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    // The demo must not change anything.
    i18n::init(std::env::args().len() == 1);
    match start() {
        Ok(start) => {
            run(start);
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", tr!("startup-error", error = error.to_string()));
            ExitCode::FAILURE
        }
    }
}

/// A made-up API with `--demo`, the one of the environment if there is a token, or
/// the one that the human gave.
fn start() -> Result<Start, Box<dyn std::error::Error>> {
    match std::env::args().nth(1).as_deref() {
        Some("--demo") => return Ok(Start::Ready(Arc::new(Demo::new()))),
        Some(other) => return Err(tr!("unknown-argument", argument = other).into()),
        None => {}
    }

    // An installed app must not depend on the folder it is started from.
    if cfg!(debug_assertions) {
        match dotenvy::dotenv() {
            Err(error) if !error.not_found() => return Err(error.into()),
            _ => {}
        }
    }
    let variable = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    Ok(match variable("API_TOKEN") {
        Some(token) => Start::Settings(Credentials {
            address: variable("API_URL")
                .or_else(|| variable("API_ADDRESS"))
                .unwrap_or_else(|| "127.0.0.1:3000".into()),
            token,
        }),
        None => Start::Saved,
    })
}

/// The one of the app on macOS, and the name of its desktop file on Linux, to find its icon.
const APP_ID: &str = "io.github.lucasglmt.le-collegue";

fn run(start: Start) {
    gpui_platform::application()
        .with_assets(gpui_kit_assets::AllAssets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            gpui_component::init(cx);
            palette::init(cx);
            cx.set_app_identity(APP_ID, APP_NAME);
            // The demo must not change anything.
            theme::init(std::env::args().len() == 1, cx);
            if std::env::args().len() == 1 {
                let file = storage::file("releases.json");
                releases::init(Arc::new(client::latest), file, cx);
                computer::init(storage::file("computer.json"), cx);
            }

            let bounds = Bounds::centered(None, size(px(1100.0), px(750.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    app_id: Some(APP_ID.into()),
                    window_min_size: Some(size(px(720.0), px(480.0))),
                    // Drawn by `top_bar`, but the system still names the window.
                    titlebar: Some(TitlebarOptions {
                        title: Some(APP_NAME.into()),
                        traffic_light_position: Some(point(px(18.0), px(21.0))),
                        ..TitleBar::title_bar_options()
                    }),
                    ..TitleBar::window_options()
                },
                |window, cx| {
                    let shell = cx.new(|cx| Shell::new(start, Arc::new(connect), window, cx));
                    cx.new(|cx| Root::new(shell, window, cx))
                },
            )
            .detach_and_log_err(cx);

            cx.activate(true);
        });
}
