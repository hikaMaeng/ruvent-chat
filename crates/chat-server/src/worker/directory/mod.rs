//! The room directory: who is in which room.
//!
//! [`Directory`] is a pure state machine: a command or a tick in, the dispatch
//! events to send out. No clock, no task, no socket. [`super`] runs it as a
//! ruvent worker that takes the `COMMAND` and `TICK` events one at a time.
//!
//! The rules (the requirement, line by line):
//!
//! * A client is its uuid. The directory never reads a card; it keeps the card
//!   a client gave when entering a room so others can show it.
//! * `create` opens a room and puts its creator in it in the same step.
//! * A client is in at most one room. `create`/`join` while in a room leaves
//!   that room first (`moved`).
//! * A room with nobody in it is removed in the step that empties it, whatever
//!   emptied it: `leave`, a closed connection, a ping timeout, a new
//!   connection of the same uuid.
//! * A command from a session that is no longer the client's (`stale`) changes nothing.
//! * Every tick is one round of the global liveness ping: `ping{round}` goes to
//!   the lobby, which every proxy and every session listens to. A proxy answers
//!   with `alive{round}`. A proxy that leaves `misses` rounds in a row
//!   unanswered is taken as dead, and all its clients leave (`ping_timeout`).
//!   Each proxy judges its own clients' `pong`s and sends `gone` for the silent ones.

use chat_protocol::events::{Command, END, LOBBY, Op, PING, PRESENCE, REPLY};
use chat_protocol::line::encode;
use chat_protocol::{ByeReason, Down, ErrorCode, LeaveReason, Liveness, LobbyChange, MemberCard, PresenceKind, ReplyBody, RoomInfo, Uuid};
use std::collections::{BTreeMap, HashMap};

/// One dispatch event to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Out {
    pub channel: Uuid,
    pub event_type: u16,
    /// A client frame line.
    pub payload: Vec<u8>,
}

impl Out {
    pub fn frame(&self) -> Down {
        chat_protocol::line::decode(&self.payload).unwrap_or(Down::Bye { reason: ByeReason::Protocol })
    }
}

/// | state | key | scope | lifetime | bound | cleared by |
/// | --- | --- | --- | --- | --- | --- |
/// | `rooms` | room uuid (= its ruvent channel) → title, members (client uuid → card) | this worker instance | `create` ~ the step its last member leaves | rooms with at least one member ≤ connected clients | [`Directory::leave_room`] |
/// | `clients` | client uuid → session channel, proxy, room | this worker instance | `hello` ~ `gone`, a newer `hello`, or its proxy declared dead | connected clients | `gone` (a proxy sends it when a session ends for any reason), [`Directory::tick`] |
/// | `proxies` | proxy id → last round it answered | this worker instance | its first command ~ `misses` unanswered rounds | live proxies + proxies dying | [`Directory::tick`] |
/// | `rev`, `round` | — | this instance | process | u64 | never; rise by one per lobby change / tick |
#[derive(Debug)]
pub struct Directory {
    epoch: Uuid,
    lobby: Uuid,
    liveness: Liveness,
    rev: u64,
    round: u64,
    rooms: BTreeMap<Uuid, Room>,
    clients: HashMap<Uuid, Client>,
    proxies: HashMap<Uuid, u64>,
}

#[derive(Debug)]
struct Room {
    title: String,
    members: BTreeMap<Uuid, String>,
}

#[derive(Debug)]
struct Client {
    session: Uuid,
    proxy: Uuid,
    room: Option<Uuid>,
}

impl Directory {
    /// `epoch` is this worker instance; `lobby` is the channel every proxy and
    /// session listens to for room list changes and pings.
    pub fn new(epoch: Uuid, lobby: Uuid, liveness: Liveness) -> Directory {
        Directory { epoch, lobby, liveness, rev: 0, round: 0, rooms: BTreeMap::new(), clients: HashMap::new(), proxies: HashMap::new() }
    }

    pub fn epoch(&self) -> Uuid {
        self.epoch
    }

    pub fn round(&self) -> u64 {
        self.round
    }

    pub fn proxies(&self) -> usize {
        self.proxies.len()
    }

    pub fn rooms(&self) -> Vec<RoomInfo> {
        self.rooms.iter().map(|(id, room)| info(*id, room)).collect()
    }

    pub fn room_of(&self, client: Uuid) -> Option<Uuid> {
        self.clients.get(&client).and_then(|c| c.room)
    }

    pub fn members(&self, room: Uuid) -> Vec<Uuid> {
        self.rooms.get(&room).map(|r| r.members.keys().copied().collect()).unwrap_or_default()
    }

    pub fn connected(&self) -> usize {
        self.clients.len()
    }

    /// Applies one command that arrived on `session`'s channel (for `alive`, the proxy's channel).
    pub fn apply(&mut self, session: Uuid, command: Command) -> Vec<Out> {
        let mut out = Vec::new();
        let Command { proxy, client, req, op } = command;
        match op {
            Op::Alive { round } => {
                // A proxy can only answer a round that was pinged.
                let round = round.min(self.round);
                let last = self.proxies.entry(proxy).or_insert(round);
                *last = (*last).max(round);
                return out;
            }
            Op::Hello => {
                self.proxies.entry(proxy).or_insert(self.round);
                self.hello(session, proxy, client, &mut out);
                return out;
            }
            _ => {}
        }
        if self.clients.get(&client).is_none_or(|c| c.session != session) {
            if !matches!(op, Op::Gone { .. }) {
                out.push(error(session, req, ErrorCode::Stale, "this session is no longer the client's"));
            }
            return out;
        }
        match op {
            Op::Hello | Op::Alive { .. } => {}
            Op::List => out.push(reply(session, req, ReplyBody::Rooms { rev: self.rev, rooms: self.rooms() })),
            Op::Create { room, title, card } => self.create(session, client, req, room, title, card, &mut out),
            Op::Join { room, card } => self.join(session, client, req, room, card, &mut out),
            Op::Leave => match self.clients.get(&client).and_then(|c| c.room) {
                Some(room) => {
                    self.leave_room(client, LeaveReason::Left, &mut out);
                    out.push(reply(session, req, ReplyBody::Left { room }));
                }
                None => out.push(error(session, req, ErrorCode::NotInRoom, "not in a room")),
            },
            Op::Gone { reason } => {
                self.leave_room(client, reason, &mut out);
                self.clients.remove(&client);
            }
        }
        out
    }

    /// One round of the global liveness ping: proxies silent for `misses`
    /// rounds lose all their clients, then `ping{round}` goes to the lobby.
    pub fn tick(&mut self) -> Vec<Out> {
        let mut out = Vec::new();
        self.round += 1;
        let misses = u64::from(self.liveness.misses);
        let pinged = self.round - 1;
        let dead: Vec<Uuid> = self.proxies.iter().filter(|(_, last)| pinged.saturating_sub(**last) >= misses).map(|(proxy, _)| *proxy).collect();
        for proxy in dead {
            self.proxies.remove(&proxy);
            let clients: Vec<Uuid> = self.clients.iter().filter(|(_, c)| c.proxy == proxy).map(|(id, _)| *id).collect();
            for client in clients {
                self.leave_room(client, LeaveReason::PingTimeout, &mut out);
                self.clients.remove(&client);
            }
        }
        out.push(Out { channel: self.lobby, event_type: PING, payload: encode(&Down::Ping { round: self.round, epoch: self.epoch }) });
        out
    }

    fn hello(&mut self, session: Uuid, proxy: Uuid, client: Uuid, out: &mut Vec<Out>) {
        if let Some(old) = self.clients.get(&client).map(|c| c.session)
            && old != session
        {
            self.leave_room(client, LeaveReason::Superseded, out);
            out.push(Out { channel: old, event_type: END, payload: encode(&Down::Bye { reason: ByeReason::Superseded }) });
        }
        let room = self.clients.get(&client).filter(|c| c.session == session).and_then(|c| c.room);
        self.clients.insert(client, Client { session, proxy, room });
        out.push(Out { channel: session, event_type: REPLY, payload: encode(&Down::Welcome { client, epoch: self.epoch, rev: self.rev, rooms: self.rooms(), liveness: self.liveness }) });
    }

    #[allow(clippy::too_many_arguments)]
    fn create(&mut self, session: Uuid, client: Uuid, req: u64, room: Uuid, title: String, card: String, out: &mut Vec<Out>) {
        if let Some(existing) = self.rooms.get(&room) {
            // The same command run twice (a rerun after a lost completion): the creator is already in.
            if existing.members.contains_key(&client) {
                out.push(self.joined(session, req, room));
            } else {
                out.push(error(session, req, ErrorCode::BadRequest, "that room id is taken"));
            }
            return;
        }
        self.leave_room(client, LeaveReason::Moved, out);
        self.rooms.insert(room, Room { title, members: BTreeMap::from([(client, card)]) });
        self.set_room(client, Some(room));
        self.lobby(LobbyChange::Upsert { room: info(room, &self.rooms[&room]) }, out);
        out.push(self.joined(session, req, room));
    }

    fn join(&mut self, session: Uuid, client: Uuid, req: u64, room: Uuid, card: String, out: &mut Vec<Out>) {
        let Some(target) = self.rooms.get(&room) else {
            out.push(error(session, req, ErrorCode::NoSuchRoom, "no such room"));
            return;
        };
        if target.members.contains_key(&client) {
            out.push(self.joined(session, req, room));
            return;
        }
        self.leave_room(client, LeaveReason::Moved, out);
        // `leave_room` cannot have removed `room`: the client was not in it.
        let Some(target) = self.rooms.get_mut(&room) else { return };
        target.members.insert(client, card.clone());
        self.set_room(client, Some(room));
        out.push(Out { channel: room, event_type: PRESENCE, payload: encode(&Down::Presence { room, client, card, kind: PresenceKind::Joined }) });
        self.lobby(LobbyChange::Upsert { room: info(room, &self.rooms[&room]) }, out);
        out.push(self.joined(session, req, room));
    }

    /// Takes `client` out of its room, if any; removes the room when that empties it.
    fn leave_room(&mut self, client: Uuid, reason: LeaveReason, out: &mut Vec<Out>) {
        let Some(room) = self.clients.get(&client).and_then(|c| c.room) else { return };
        self.set_room(client, None);
        let Some(entry) = self.rooms.get_mut(&room) else { return };
        let card = entry.members.remove(&client).unwrap_or_default();
        if entry.members.is_empty() {
            self.rooms.remove(&room);
            self.lobby(LobbyChange::Remove { room }, out);
        } else {
            let summary = info(room, entry);
            out.push(Out { channel: room, event_type: PRESENCE, payload: encode(&Down::Presence { room, client, card, kind: PresenceKind::Left { reason } }) });
            self.lobby(LobbyChange::Upsert { room: summary }, out);
        }
    }

    fn set_room(&mut self, client: Uuid, room: Option<Uuid>) {
        if let Some(c) = self.clients.get_mut(&client) {
            c.room = room;
        }
    }

    fn lobby(&mut self, change: LobbyChange, out: &mut Vec<Out>) {
        self.rev += 1;
        out.push(Out { channel: self.lobby, event_type: LOBBY, payload: encode(&Down::Lobby { rev: self.rev, change }) });
    }

    fn joined(&self, session: Uuid, req: u64, room: Uuid) -> Out {
        let entry = &self.rooms[&room];
        let members = entry.members.iter().map(|(client, card)| MemberCard { client: *client, card: card.clone() }).collect();
        reply(session, req, ReplyBody::Joined { room: info(room, entry), members })
    }
}

fn info(id: Uuid, room: &Room) -> RoomInfo {
    RoomInfo { id, title: room.title.clone(), members: u32::try_from(room.members.len()).unwrap_or(u32::MAX) }
}

fn reply(session: Uuid, req: u64, body: ReplyBody) -> Out {
    Out { channel: session, event_type: REPLY, payload: encode(&Down::Reply { req, body }) }
}

fn error(session: Uuid, req: u64, code: ErrorCode, message: &str) -> Out {
    Out { channel: session, event_type: REPLY, payload: encode(&Down::Error { req, code, message: message.into() }) }
}

#[cfg(test)]
mod tests;
