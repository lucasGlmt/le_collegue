//! Skills that can be given to agents.
//!
//! - [`files`] lets them work on the files of a single directory;
//! - [`web`] lets them read web pages.

#![warn(missing_docs)]

pub mod files;
mod html;
mod text;
pub mod web;
