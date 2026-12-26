//! What documents made by other programs hold: their text and images for agents, their tables for scripts,
//! and what they look like for the human.
//!
//! Documents may come from anywhere: a damaged or a malicious one only gives an error.

#![warn(missing_docs)]

mod csv;
mod image;
mod pages;
mod text;

/// Why a document can't be read, for whoever asked for it.
pub type Error = Box<dyn std::error::Error + Send + Sync>;

pub use csv::csv;
pub use image::{Image, image, is_image};
pub use pages::{Pages, Picture};
pub use text::{decode, docx, pdf, pptx, sheets, table, xlsx};
