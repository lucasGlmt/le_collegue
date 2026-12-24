//! Skills that can be given to agents.
//!
//! - [`files`] lets them work on the files of a single directory;
//! - [`manage`] lets the human change these files;
//! - [`mail`] lets them read and send mails;
//! - [`web`] lets them read web pages.

#![warn(missing_docs)]

mod extract;
pub mod files;
mod html;
pub mod mail;
pub mod manage;
pub mod projects;
mod text;
pub mod web;
