//! Skills that can be given to agents.
//!
//! - [`files`] lets them work on the files of a single directory;
//! - [`manage`] lets the human change these files;
//! - [`mail`] lets them read and send mails;
//! - [`script`] lets them compute with programs;
//! - [`web`] lets them read web pages.

#![warn(missing_docs)]

mod extract;
pub mod files;
mod html;
pub mod mail;
pub mod manage;
pub mod projects;
pub mod script;
mod text;
pub mod web;
