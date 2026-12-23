//! Pieces of screens. They show what they are given, and know nothing about the
//! API nor the state.

mod error_alert;
mod journal;
mod message;
mod notes;
mod raw_text;
mod status_tag;

pub use error_alert::error_alert;
pub use journal::journal;
pub use message::message;
pub use notes::notes;
pub use raw_text::raw_text;
pub use status_tag::status_tag;
