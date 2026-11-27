//! What one session believes about its client's room, and what that means for
//! the events reaching it. Pure: the session task does the subscribing.
//!
//! The directory is the authority. The view follows the directory's answers:
//!
//! * Before a `create`/`join` is sent, the session subscribes the target room,
//!   so nothing said there after the client enters can be missed. Until the
//!   answer arrives the room's events are dropped (they were said before the
//!   client was in).
//! * A `joined` answer makes the room current and drops the subscription of
//!   the room the client was moved out of.
//! * An error answer to the pending `create`/`join` drops the target's subscription.

use chat_protocol::events::{END, REPLY};
use chat_protocol::{Down, ReplyBody, Uuid};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Forward,
    Drop,
    /// The directory ended this session (`superseded`): forward, then close.
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Subscribe(Uuid),
    Unsubscribe(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pending {
    req: u64,
    room: Uuid,
}

/// | state | meaning | cleared |
/// | --- | --- | --- |
/// | `current` | the room the directory last said the client is in | `left` answer, or replaced by the next `joined` |
/// | `pending` | the one `create`/`join` sent and not yet answered | its answer |
#[derive(Clone, Debug)]
pub struct View {
    session: Uuid,
    lobby: Uuid,
    current: Option<Uuid>,
    pending: Option<Pending>,
}

impl View {
    pub fn new(session: Uuid, lobby: Uuid) -> View {
        View { session, lobby, current: None, pending: None }
    }

    pub fn current(&self) -> Option<Uuid> {
        self.current
    }

    /// Before sending a `create`/`join` for `room`. `Err` while another one is
    /// unanswered. `Ok(Some(room))`: subscribe it first.
    pub fn begin_enter(&mut self, req: u64, room: Uuid) -> Result<Option<Uuid>, &'static str> {
        if self.pending.is_some() {
            return Err("another create or join is still waiting for its answer");
        }
        self.pending = Some(Pending { req, room });
        Ok((self.current != Some(room)).then_some(room))
    }

    /// The `create`/`join` could not be sent after all.
    pub fn abandon_enter(&mut self) -> Option<Action> {
        let pending = self.pending.take()?;
        (self.current != Some(pending.room)).then_some(Action::Unsubscribe(pending.room))
    }

    /// A directory answer on the session channel.
    pub fn on_reply(&mut self, frame: &Down) -> Vec<Action> {
        let mut actions = Vec::new();
        match frame {
            Down::Reply { body: ReplyBody::Joined { room, .. }, .. } => {
                let room = room.id;
                let subscribed = self.current == Some(room) || self.pending.is_some_and(|p| p.room == room);
                if let Some(old) = self.current.filter(|old| *old != room) {
                    actions.push(Action::Unsubscribe(old));
                }
                if !subscribed {
                    actions.push(Action::Subscribe(room));
                }
                if let Some(other) = self.pending.filter(|p| p.room != room) {
                    // Not expected (one pending at a time), but never keep a stray subscription.
                    actions.push(Action::Unsubscribe(other.room));
                }
                self.pending = None;
                self.current = Some(room);
            }
            Down::Reply { body: ReplyBody::Left { room }, .. } => {
                if self.current == Some(*room) {
                    self.current = None;
                }
                if self.pending.is_none_or(|p| p.room != *room) {
                    actions.push(Action::Unsubscribe(*room));
                }
            }
            Down::Error { req, .. } => {
                if let Some(pending) = self.pending.filter(|p| p.req == *req) {
                    self.pending = None;
                    if self.current != Some(pending.room) {
                        actions.push(Action::Unsubscribe(pending.room));
                    }
                }
            }
            _ => {}
        }
        actions
    }

    /// What to do with an event that reached this session's fan-out member.
    pub fn route(&self, channel: Uuid, event_type: u16) -> Route {
        if channel == self.session {
            return match event_type {
                REPLY => Route::Forward,
                END => Route::End,
                _ => Route::Drop,
            };
        }
        if channel == self.lobby {
            return Route::Forward;
        }
        if self.current == Some(channel) {
            return Route::Forward;
        }
        Route::Drop
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chat_protocol::events::{LOBBY, MESSAGE, PRESENCE};
    use chat_protocol::{ErrorCode, RoomInfo};

    fn joined(req: u64, room: Uuid) -> Down {
        Down::Reply { req, body: ReplyBody::Joined { room: RoomInfo { id: room, title: String::new(), members: 1 }, members: vec![] } }
    }

    fn setup() -> (View, Uuid, Uuid) {
        let session = Uuid::now_v7();
        let lobby = Uuid::now_v7();
        (View::new(session, lobby), session, lobby)
    }

    #[test]
    fn a_room_being_entered_is_subscribed_first_and_its_events_dropped_until_the_answer() {
        let (mut v, _, _) = setup();
        let room = Uuid::now_v7();
        assert_eq!(v.begin_enter(1, room), Ok(Some(room)));
        assert_eq!(v.route(room, PRESENCE), Route::Drop);
        assert_eq!(v.route(room, MESSAGE), Route::Drop);
        assert!(v.on_reply(&joined(1, room)).is_empty());
        assert_eq!(v.current(), Some(room));
        assert_eq!(v.route(room, MESSAGE), Route::Forward);
    }

    #[test]
    fn moving_to_another_room_unsubscribes_the_old_one_after_the_answer() {
        let (mut v, _, _) = setup();
        let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
        v.begin_enter(1, a).unwrap();
        v.on_reply(&joined(1, a));
        assert_eq!(v.begin_enter(2, b), Ok(Some(b)));
        assert_eq!(v.route(a, MESSAGE), Route::Forward, "still in a until the directory says otherwise");
        assert_eq!(v.on_reply(&joined(2, b)), vec![Action::Unsubscribe(a)]);
        assert_eq!(v.route(a, MESSAGE), Route::Drop);
    }

    #[test]
    fn one_enter_at_a_time() {
        let (mut v, _, _) = setup();
        v.begin_enter(1, Uuid::now_v7()).unwrap();
        assert!(v.begin_enter(2, Uuid::now_v7()).is_err());
    }

    #[test]
    fn a_refused_enter_drops_the_early_subscription() {
        let (mut v, _, _) = setup();
        let room = Uuid::now_v7();
        v.begin_enter(4, room).unwrap();
        let refused = Down::Error { req: 4, code: ErrorCode::NoSuchRoom, message: String::new() };
        assert_eq!(v.on_reply(&refused), vec![Action::Unsubscribe(room)]);
        assert_eq!(v.current(), None);
        assert!(v.begin_enter(5, room).is_ok(), "nothing pending any more");
    }

    #[test]
    fn rejoining_the_current_room_needs_no_new_subscription() {
        let (mut v, _, _) = setup();
        let room = Uuid::now_v7();
        v.begin_enter(1, room).unwrap();
        v.on_reply(&joined(1, room));
        assert_eq!(v.begin_enter(2, room), Ok(None));
        assert!(v.on_reply(&joined(2, room)).is_empty());
        assert_eq!(v.route(room, MESSAGE), Route::Forward);
    }

    #[test]
    fn leaving_unsubscribes_and_the_lobby_and_answers_always_pass() {
        let (mut v, session, lobby) = setup();
        let room = Uuid::now_v7();
        v.begin_enter(1, room).unwrap();
        v.on_reply(&joined(1, room));
        assert_eq!(v.on_reply(&Down::Reply { req: 2, body: ReplyBody::Left { room } }), vec![Action::Unsubscribe(room)]);
        assert_eq!(v.current(), None);
        assert_eq!(v.route(lobby, LOBBY), Route::Forward);
        assert_eq!(v.route(session, REPLY), Route::Forward);
        assert_eq!(v.route(session, END), Route::End);
        assert_eq!(v.route(Uuid::now_v7(), MESSAGE), Route::Drop);
    }
}
