use client::Error;
use gpui::IntoElement;
use gpui_component::alert::Alert;

use crate::labels;

pub fn error_alert(error: &Error) -> impl IntoElement + use<> {
    Alert::error("error", labels::error(error))
}
