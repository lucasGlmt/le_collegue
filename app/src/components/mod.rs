//! Pieces of screens. They show what they are given, and know nothing about the
//! API nor the state.

mod confirm;
mod error_alert;
mod journal;
mod message;
mod notes;
mod raw_text;
mod rich_text;
mod status_tag;
mod toast;

pub use confirm::confirm;
pub use error_alert::error_alert;
pub use journal::journal;
pub use message::message;
pub use notes::notes;
pub use raw_text::raw_text;
pub use rich_text::rich_text;
pub use status_tag::status_tag;
pub use toast::{toast, toast_error, toast_warning};
