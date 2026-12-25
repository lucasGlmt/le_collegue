use client::Error;
use gpui::{App, SharedString, Window};
use gpui_component::WindowExt;
use gpui_component::notification::Notification;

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
