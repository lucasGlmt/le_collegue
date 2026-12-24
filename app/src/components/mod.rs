//! Pieces of screens. They show what they are given, and know nothing about the
//! API nor the state.

mod appear;
mod avatar;
mod bar_chart;
mod confirm;
mod entrance;
mod error_alert;
mod file_card;
mod file_icon;
mod journal;
mod message;
mod notes;
mod presence;
mod promises;
mod raw_text;
mod replying;
mod rich_text;
mod sprint;
mod status_tag;
mod suggestions;
mod timeline;
mod toast;
mod top_bar;

pub use appear::{appear, slow_down};
pub use avatar::{Author, avatar, avatar_size};
pub use bar_chart::{Bar, bar_chart, meter};
pub use confirm::confirm;
pub use entrance::{Arrival, entrance};
pub use error_alert::error_alert;
pub use file_card::{FileOpener, file_card};
pub use file_icon::{FileKind, file_icon};
pub use journal::journal;
pub use message::{Content, Message, message};
pub use notes::notes;
pub use presence::presence;
pub use promises::promises;
pub use raw_text::raw_text;
pub use replying::replying;
pub use rich_text::rich_text;
pub use sprint::{Pace, sprint};
pub use status_tag::status_tag;
pub use suggestions::{Reference, Typing, suggestions};
pub use timeline::timeline;
pub use toast::{toast, toast_error, toast_warning};
pub use top_bar::{TOP_BAR_HEIGHT, top_bar};
