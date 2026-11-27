//! The chat's shared vocabulary.
//!
//! | module | what it is |
//! | --- | --- |
//! | [`frame`] | client ↔ chat server frames ([`Up`], [`Down`]) and the values in them |
//! | [`line`] | one frame per line: encoding, decoding and a bounded line reader |
//! | [`events`] | ruvent event types and the directory command payload |
//!
//! The server knows a client only by its uuid. A `card` is whatever the client
//! wants others to see next to that uuid (the TUI puts the nickname there); the
//! server copies it and never reads it.

pub mod events;
pub mod frame;
pub mod line;

pub use frame::{ByeReason, Down, ErrorCode, LeaveReason, Liveness, LobbyChange, MemberCard, PresenceKind, ReplyBody, RoomInfo, Up};
pub use uuid::Uuid;

/// The client protocol version a `hello` must carry.
pub const PROTOCOL_VERSION: u32 = 1;
