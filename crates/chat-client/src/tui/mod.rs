//! The terminal UI.
//!
//! [`app::App`] turns keys and connection events into state changes and
//! [`app::Effect`]s (connect, send a frame, quit); it does no socket I/O. [`ui::draw`] draws
//! an `App`. The `chat` binary wires both to a terminal and a [`crate::net`] connection.

pub mod app;
pub mod ui;
