use client::{Error, Release};
use gpui::{App, InteractiveElement, SharedString, Window};
use gpui_component::WindowExt;
use gpui_component::button::Button;
use gpui_component::notification::Notification;

use crate::i18n::tr;
use crate::labels;

/// Says for a few seconds that something is done.
pub fn toast(text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::success(text), cx);
}

/// Tells what is being done, but not finished.
pub fn toast_info(text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::info(text), cx);
}

/// Says for a few seconds that something is not as expected.
pub fn toast_warning(text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::warning(text), cx);
}

/// Says that something failed, until the human closes it.
pub fn toast_error(error: &Error, window: &mut Window, cx: &mut App) {
    let notification = Notification::error(labels::error(error)).autohide(false);
    window.push_notification(notification, cx);
}

/// Offers a new version of the app, until the human closes it.
pub fn toast_release(release: &Release, server: &str, window: &mut Window, cx: &mut App) {
    let url = release.url();
    let notification = Notification::info(labels::release_help(release, server))
        .title(tr!("release-new", version = release.version.as_str()))
        .autohide(false)
        .action(move |_, _, _| {
            let url = url.clone();
            Button::new("see-release")
                .debug_selector(|| "see-release".into())
                .label(tr!("release-see"))
                .on_click(move |_, _, cx| cx.open_url(&url))
        });
    window.push_notification(notification, cx);
}
