//! What the client knows, built only from server frames. Pure.
//!
//! * The room list follows `welcome`, `rooms` answers and `lobby` changes,
//!   ordered by the directory revision: a change at or below the list's
//!   revision is already in it.
//! * Messages and presence of a room other than the current one are ignored
//!   (they can arrive while the client is moving between rooms).
//! * Names come from cards. A member whose card is empty shows a short uuid.

use chat_protocol::{ByeReason, Down, LeaveReason, LobbyChange, PresenceKind, ReplyBody, RoomInfo, Uuid};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Message { from: Uuid, name: String, text: String, mine: bool },
    Notice(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurrentRoom {
    pub info: RoomInfo,
    /// client uuid → card (the nickname, for this TUI).
    pub members: BTreeMap<Uuid, String>,
}

/// | state | bound | cleared |
/// | --- | --- | --- |
/// | `rooms` | rooms the server lists | `remove` changes, a newer list |
/// | `log` | `history` lines (oldest dropped) | entering another room |
#[derive(Clone, Debug)]
pub struct State {
    pub me: Uuid,
    pub rev: u64,
    pub rooms: BTreeMap<Uuid, RoomInfo>,
    pub room: Option<CurrentRoom>,
    pub log: VecDeque<Line>,
    pub history: usize,
    /// The last error or note for the status line.
    pub status: Option<String>,
    pub welcomed: bool,
    pub closed: Option<String>,
}

/// Lines kept for the current room by default.
pub const HISTORY: usize = 500;

pub fn short(id: &Uuid) -> String {
    id.simple().to_string()[..8].to_owned()
}

pub fn name_of(card: &str, id: &Uuid) -> String {
    if card.is_empty() { short(id) } else { card.to_owned() }
}

fn reason_text(reason: LeaveReason) -> &'static str {
    match reason {
        LeaveReason::Left => "나감",
        LeaveReason::Moved => "다른 방으로 이동",
        LeaveReason::Disconnected => "연결 끊김",
        LeaveReason::PingTimeout => "생존 확인 무응답",
        LeaveReason::Superseded => "다른 곳에서 다시 접속",
    }
}

pub fn bye_text(reason: ByeReason) -> &'static str {
    match reason {
        ByeReason::PingTimeout => "생존 확인에 응답하지 않아 끊겼다",
        ByeReason::Superseded => "같은 uuid로 다른 곳에서 접속해 끊겼다",
        ByeReason::Slow => "수신이 너무 느려 끊겼다",
        ByeReason::Protocol => "서버가 받을 수 없는 프레임을 보내 끊겼다",
        ByeReason::Shutdown => "서버가 종료되었다",
        ByeReason::Restarted => "채팅 워커가 재시작되어 연결이 끊겼다",
    }
}

impl State {
    pub fn new(me: Uuid) -> State {
        State { me, rev: 0, rooms: BTreeMap::new(), room: None, log: VecDeque::new(), history: HISTORY, status: None, welcomed: false, closed: None }
    }

    pub fn room_list(&self) -> Vec<&RoomInfo> {
        self.rooms.values().collect()
    }

    fn push(&mut self, line: Line) {
        self.log.push_back(line);
        while self.log.len() > self.history {
            self.log.pop_front();
        }
    }

    fn replace_rooms(&mut self, rev: u64, rooms: Vec<RoomInfo>) {
        if rev < self.rev {
            return;
        }
        self.rev = rev;
        self.rooms = rooms.into_iter().map(|r| (r.id, r)).collect();
    }

    pub fn apply(&mut self, frame: Down) {
        match frame {
            Down::Welcome { rev, rooms, .. } => {
                self.welcomed = true;
                self.replace_rooms(rev, rooms);
            }
            Down::Reply { body, .. } => match body {
                ReplyBody::Rooms { rev, rooms } => self.replace_rooms(rev, rooms),
                ReplyBody::Joined { room, members } => {
                    let same = self.room.as_ref().is_some_and(|r| r.info.id == room.id);
                    if !same {
                        self.log.clear();
                        self.push(Line::Notice(format!("'{}' 방에 들어왔다", room.title)));
                    }
                    self.rooms.insert(room.id, room.clone());
                    self.room = Some(CurrentRoom { info: room, members: members.into_iter().map(|m| (m.client, m.card)).collect() });
                    self.status = None;
                }
                ReplyBody::Left { room } => {
                    if self.room.as_ref().is_some_and(|r| r.info.id == room) {
                        self.room = None;
                        self.log.clear();
                    }
                    self.status = Some("방에서 나왔다".into());
                }
                ReplyBody::Sent => {}
            },
            Down::Error { message, .. } => self.status = Some(message),
            Down::Lobby { rev, change } => {
                if rev <= self.rev {
                    return;
                }
                self.rev = rev;
                match change {
                    LobbyChange::Upsert { room } => {
                        if let Some(current) = self.room.as_mut().filter(|r| r.info.id == room.id) {
                            current.info = room.clone();
                        }
                        self.rooms.insert(room.id, room);
                    }
                    LobbyChange::Remove { room } => {
                        self.rooms.remove(&room);
                    }
                }
            }
            Down::Presence { room, client, card, kind } => {
                let Some(current) = self.room.as_mut().filter(|r| r.info.id == room) else { return };
                let name = name_of(&card, &client);
                let line = match kind {
                    PresenceKind::Joined => {
                        current.members.insert(client, card);
                        format!("{name} 님이 들어왔다")
                    }
                    PresenceKind::Left { reason } => {
                        current.members.remove(&client);
                        format!("{name} 님이 나갔다 ({})", reason_text(reason))
                    }
                };
                self.push(Line::Notice(line));
            }
            Down::Message { room, from, card, text } => {
                if self.room.as_ref().is_none_or(|r| r.info.id != room) {
                    return;
                }
                let name = name_of(&card, &from);
                let mine = from == self.me;
                self.push(Line::Message { from, name, text, mine });
            }
            Down::Ping { .. } => {}
            Down::Bye { reason } => self.closed = Some(bye_text(reason).into()),
        }
    }
}

#[cfg(test)]
mod tests;
