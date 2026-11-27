//! What the chat server puts on ruvent.
//!
//! | type | kind | channel | from → to | payload |
//! | --- | --- | --- | --- | --- |
//! | [`COMMAND`] | claimable | the session's channel | gateway → directory worker | [`Command`] (JSON) |
//! | [`REPLY`] | dispatch | the session's channel | directory → that session | a [`Down`](crate::Down) line: `welcome`, `reply` or `error` |
//! | [`END`] | dispatch | the session's channel | directory → that session | a `bye` line (`superseded`) |
//! | [`LOBBY`] | dispatch | the lobby channel | directory → every session | a `lobby` line |
//! | [`PRESENCE`] | dispatch | the room's channel | directory → the room's sessions | a `presence` line |
//! | [`MESSAGE`] | dispatch | the room's channel | gateway → the room's sessions | a `message` line |
//!
//! Every dispatch payload is already the client frame, newline included, so the
//! gateway writes it to each socket as it is and never encodes per recipient.
//!
//! Commands of one session share one channel, so the event server keeps them in
//! order (one lane per channel and type); the directory worker takes one at a time.

use crate::frame::LeaveReason;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const COMMAND: u16 = 10;
pub const REPLY: u16 = 110;
pub const END: u16 = 111;
pub const LOBBY: u16 = 120;
pub const PRESENCE: u16 = 130;
pub const MESSAGE: u16 = 131;

/// One directory command. The channel it is registered on is the session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    /// The chat server instance that sent it. A directory drops commands of
    /// other instances (left in a journal by an earlier run).
    pub instance: Uuid,
    pub client: Uuid,
    /// The client's request number, 0 for commands the gateway makes itself.
    pub req: u64,
    pub op: Op,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// A connection for `client` opened on this session.
    Hello,
    List,
    /// `room` is picked by the gateway, so running the command twice opens one room.
    Create {
        room: Uuid,
        title: String,
        card: String,
    },
    Join {
        room: Uuid,
        card: String,
    },
    Leave,
    /// The session ended: closed, ping timeout. No answer.
    Gone {
        reason: LeaveReason,
    },
}

impl Command {
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Command, serde_json::Error> {
        serde_json::from_slice(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_round_trips() {
        for op in [
            Op::Hello,
            Op::List,
            Op::Create { room: Uuid::now_v7(), title: "t".into(), card: "c".into() },
            Op::Join { room: Uuid::now_v7(), card: "c".into() },
            Op::Leave,
            Op::Gone { reason: LeaveReason::PingTimeout },
        ] {
            let command = Command { instance: Uuid::new_v4(), client: Uuid::new_v4(), req: 7, op };
            assert_eq!(Command::from_bytes(&command.to_bytes()).unwrap(), command);
        }
    }

    #[test]
    fn dispatch_types_are_not_claimable_types() {
        for t in [REPLY, END, LOBBY, PRESENCE, MESSAGE] {
            assert_ne!(t, COMMAND);
            assert_ne!(t, 0, "type 0 is the event server's own");
        }
    }
}
