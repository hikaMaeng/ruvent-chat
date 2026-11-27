//! Client ↔ chat server frames.
//!
//! Every frame is a JSON object with a `t` tag. Requests carry a `req` number the
//! client picks; the answer (`reply` or `error`) carries it back. Everything else
//! the server sends is unsolicited: lobby changes, presence, messages, pings.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Client → server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Up {
    /// The first frame of a connection. `client` is the client's own uuid.
    Hello { version: u32, client: Uuid },
    /// The room list.
    List { req: u64 },
    /// Open a room and enter it at once.
    Create { req: u64, title: String, card: String },
    /// Enter a room. Being in another room leaves it first (one room at a time).
    Join { req: u64, room: Uuid, card: String },
    /// Leave the current room.
    Leave { req: u64 },
    /// A message to the current room.
    Say { req: u64, text: String, card: String },
    /// The answer to [`Down::Ping`] of the same round.
    Pong { round: u64 },
    /// The client is going away.
    Bye,
}

/// Server → client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Down {
    /// The answer to `hello`: the room list at directory revision `rev` and the
    /// liveness rule. `epoch` names the chat worker instance that holds the directory.
    Welcome {
        client: Uuid,
        epoch: Uuid,
        rev: u64,
        rooms: Vec<RoomInfo>,
        liveness: Liveness,
    },
    Reply {
        req: u64,
        body: ReplyBody,
    },
    Error {
        req: u64,
        code: ErrorCode,
        message: String,
    },
    /// A room list change. Apply it only when `rev` is above the list's revision.
    Lobby {
        rev: u64,
        change: LobbyChange,
    },
    /// Someone entered or left `room`.
    Presence {
        room: Uuid,
        client: Uuid,
        card: String,
        kind: PresenceKind,
    },
    Message {
        room: Uuid,
        from: Uuid,
        card: String,
        text: String,
    },
    /// The global liveness ping, sent by the chat worker through every proxy.
    /// Answer with `pong` of the same round. `epoch` is the worker instance.
    Ping {
        round: u64,
        epoch: Uuid,
    },
    /// The server ends the connection.
    Bye {
        reason: ByeReason,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReplyBody {
    Rooms {
        rev: u64,
        rooms: Vec<RoomInfo>,
    },
    /// `create` and `join`: the room and who is in it, the asker included.
    Joined {
        room: RoomInfo,
        members: Vec<MemberCard>,
    },
    Left {
        room: Uuid,
    },
    /// `say` was handed to the room.
    Sent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum LobbyChange {
    /// A room appeared or its head count changed.
    Upsert { room: RoomInfo },
    /// The room is gone (nobody left in it).
    Remove { room: Uuid },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PresenceKind {
    Joined,
    Left { reason: LeaveReason },
}

/// Why someone left a room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaveReason {
    /// `leave`.
    Left,
    /// Entered another room.
    Moved,
    /// The connection closed.
    Disconnected,
    /// Did not answer the liveness ping.
    PingTimeout,
    /// The same client uuid connected again.
    Superseded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NoSuchRoom,
    NotInRoom,
    /// A field is empty, too long or malformed.
    BadRequest,
    /// The request reached the directory from a session that is no longer the client's.
    Stale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ByeReason {
    PingTimeout,
    Superseded,
    /// The client did not read fast enough.
    Slow,
    /// A frame the server could not accept.
    Protocol,
    Shutdown,
    /// The chat worker restarted; the rooms this connection was in are gone.
    Restarted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomInfo {
    pub id: Uuid,
    pub title: String,
    pub members: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberCard {
    pub client: Uuid,
    pub card: String,
}

/// The liveness rule a client is held to: a ping every `interval_ms`; a client
/// that leaves `misses` pings in a row unanswered is removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Liveness {
    pub interval_ms: u64,
    pub misses: u32,
}

#[cfg(test)]
mod tests;
