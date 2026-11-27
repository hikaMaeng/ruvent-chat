//! The chat client.
//!
//! | module | what it is |
//! | --- | --- |
//! | [`profile`] | the client's uuid and nickname, kept in a file on the client |
//! | [`net`] | one full-duplex connection: a reader and a writer task, automatic `pong` |
//! | [`model`] | what the client knows: rooms, the current room, members, the message log |
//! | [`tui`] | the terminal UI: key handling ([`tui::app`]) and drawing ([`tui::ui`]) |
//!
//! The server never sees the nickname as a nickname: the client puts it in the
//! `card` of `create`, `join` and `say`, and reads it back from others' cards.

pub mod model;
pub mod net;
pub mod profile;
pub mod tui;
