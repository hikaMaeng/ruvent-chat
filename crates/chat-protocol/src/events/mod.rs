//! What the chat puts on ruvent.
//!
//! | type | kind | channel | from → to | payload |
//! | --- | --- | --- | --- | --- |
//! | [`COMMAND`] | claimable | a session's channel (client commands) or a proxy's own channel (`alive`) | proxy → chat worker | [`Command`] (JSON) |
//! | [`TICK`] | claimable | the worker's own channel | chat worker → itself | [`Tick`] (JSON) |
//! | [`REPLY`] | dispatch | the session's channel | worker → that session | a [`Down`](crate::Down) line: `welcome`, `reply` or `error` |
//! | [`END`] | dispatch | the session's channel | worker → that session | a `bye` line (`superseded`) |
//! | [`LOBBY`] | dispatch | the lobby channel | worker → every session | a `lobby` line |
//! | [`PING`] | dispatch | the lobby channel | worker → every proxy and session | a `ping` line |
//! | [`PRESENCE`] | dispatch | the room's channel | worker → the room's sessions | a `presence` line |
//! | [`MESSAGE`] | dispatch | the room's channel | proxy → the room's sessions | a `message` line |
//!
//! Every dispatch payload is already the client frame, newline included, so a
//! proxy writes it to each socket as it is and never encodes per recipient.
//!
//! The numbers are 1000 and up so the chat can share an event server with
//! apibond (its types are 1–199). Commands of one session share one channel, so
//! the event server keeps them in order (one lane per channel and type); the
//! worker takes one command or tick at a time.

use crate::frame::LeaveReason;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const COMMAND: u16 = 1000;
pub const TICK: u16 = 1001;
pub const REPLY: u16 = 1010;
pub const END: u16 = 1011;
pub const LOBBY: u16 = 1020;
pub const PING: u16 = 1021;
pub const PRESENCE: u16 = 1030;
pub const MESSAGE: u16 = 1031;

/// Every type the chat uses.
pub const ALL: [u16; 8] = [COMMAND, TICK, REPLY, END, LOBBY, PING, PRESENCE, MESSAGE];

/// The default lobby channel: a fixed UUIDv7 every proxy and the worker agree on
/// (configurable on both sides).
pub const LOBBY_CHANNEL: Uuid = Uuid::from_u128(0x0190_0000_0000_7000_8000_0000_0000_c4a7);

/// One command to the chat worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    /// The proxy that sent it (its instance id, new at every start). The worker
    /// removes every client of a proxy that stops answering the global ping.
    pub proxy: Uuid,
    /// The client, or nil for the proxy's own `alive`.
    pub client: Uuid,
    /// The client's request number, 0 for commands the proxy makes itself.
    pub req: u64,
    pub op: Op,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// A connection for `client` opened on this session.
    Hello,
    List,
    /// `room` is picked by the proxy, so running the command twice opens one room.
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
    /// The proxy saw the worker's ping of `round` (its own liveness). No answer.
    Alive {
        round: u64,
    },
}

/// The worker's round tick, registered by its own timer and run like a command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tick {
    /// The worker instance that registered it; another instance's ticks are dropped.
    pub epoch: Uuid,
}

fn json<T: Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_default()
}

impl Command {
    pub fn to_bytes(&self) -> Vec<u8> {
        json(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Command, serde_json::Error> {
        serde_json::from_slice(bytes)
    }
}

impl Tick {
    pub fn to_bytes(&self) -> Vec<u8> {
        json(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Tick, serde_json::Error> {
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
            Op::Alive { round: 9 },
        ] {
            let command = Command { proxy: Uuid::now_v7(), client: Uuid::new_v4(), req: 7, op };
            assert_eq!(Command::from_bytes(&command.to_bytes()).unwrap(), command);
        }
        let tick = Tick { epoch: Uuid::new_v4() };
        assert_eq!(Tick::from_bytes(&tick.to_bytes()).unwrap(), tick);
    }

    #[test]
    fn the_types_are_distinct_and_clear_of_apibond_and_the_server() {
        for (i, a) in ALL.iter().enumerate() {
            assert!(*a >= 1000, "apibond uses 1–199, the event server 0");
            assert!(ALL[i + 1..].iter().all(|b| b != a));
        }
    }

    #[test]
    fn the_default_lobby_channel_is_a_uuid_v7() {
        assert_eq!(LOBBY_CHANNEL.get_version_num(), 7);
        assert_eq!(LOBBY_CHANNEL.get_variant(), uuid::Variant::RFC4122);
    }
}
