use super::*;
use chat_protocol::{Liveness, MemberCard};

fn info(id: Uuid, title: &str, members: u32) -> RoomInfo {
    RoomInfo { id, title: title.into(), members }
}

fn welcome(rev: u64, rooms: Vec<RoomInfo>) -> Down {
    Down::Welcome { client: Uuid::nil(), epoch: Uuid::nil(), rev, rooms, liveness: Liveness { interval_ms: 1, misses: 1 } }
}

#[test]
fn lobby_changes_apply_in_revision_order_and_old_ones_are_ignored() {
    let mut s = State::new(Uuid::new_v4());
    let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
    s.apply(welcome(5, vec![info(a, "a", 1)]));
    s.apply(Down::Lobby { rev: 5, change: LobbyChange::Remove { room: a } });
    assert_eq!(s.rooms.len(), 1, "rev 5 is already in the list");
    s.apply(Down::Lobby { rev: 6, change: LobbyChange::Upsert { room: info(b, "b", 1) } });
    s.apply(Down::Lobby { rev: 7, change: LobbyChange::Remove { room: a } });
    assert_eq!(s.room_list().iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), vec!["b"]);
    s.apply(Down::Reply { req: 1, body: ReplyBody::Rooms { rev: 6, rooms: vec![] } });
    assert_eq!(s.rooms.len(), 1, "an older list does not replace a newer one");
}

#[test]
fn joining_shows_the_members_by_card_and_presence_updates_them() {
    let me = Uuid::new_v4();
    let other = Uuid::new_v4();
    let room = Uuid::now_v7();
    let mut s = State::new(me);
    s.apply(Down::Reply { req: 1, body: ReplyBody::Joined { room: info(room, "general", 1), members: vec![MemberCard { client: me, card: "나".into() }] } });
    s.apply(Down::Presence { room, client: other, card: "bob".into(), kind: PresenceKind::Joined });
    assert_eq!(s.room.as_ref().unwrap().members.get(&other).map(String::as_str), Some("bob"));
    s.apply(Down::Presence { room, client: other, card: "bob".into(), kind: PresenceKind::Left { reason: LeaveReason::PingTimeout } });
    assert!(!s.room.as_ref().unwrap().members.contains_key(&other));
    assert!(matches!(s.log.back(), Some(Line::Notice(text)) if text.contains("bob") && text.contains("생존 확인")));
}

#[test]
fn messages_of_other_rooms_are_ignored_and_mine_are_marked() {
    let me = Uuid::new_v4();
    let room = Uuid::now_v7();
    let mut s = State::new(me);
    s.apply(Down::Message { room, from: me, card: "x".into(), text: "lost".into() });
    assert!(s.log.is_empty(), "not in a room");
    s.apply(Down::Reply { req: 1, body: ReplyBody::Joined { room: info(room, "g", 1), members: vec![] } });
    s.apply(Down::Message { room: Uuid::now_v7(), from: me, card: "x".into(), text: "elsewhere".into() });
    s.apply(Down::Message { room, from: me, card: "나".into(), text: "hi".into() });
    s.apply(Down::Message { room, from: Uuid::new_v4(), card: String::new(), text: "yo".into() });
    let messages: Vec<_> = s.log.iter().filter_map(|l| if let Line::Message { name, text, mine, .. } = l { Some((name.clone(), text.clone(), *mine)) } else { None }).collect();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0], ("나".into(), "hi".into(), true));
    assert_eq!(messages[1].0.len(), 8, "an empty card shows a short uuid");
    assert!(!messages[1].2);
}

#[test]
fn the_log_keeps_only_the_newest_lines() {
    let room = Uuid::now_v7();
    let mut s = State::new(Uuid::new_v4());
    s.history = 3;
    s.apply(Down::Reply { req: 1, body: ReplyBody::Joined { room: info(room, "g", 1), members: vec![] } });
    for n in 0..10 {
        s.apply(Down::Message { room, from: Uuid::nil(), card: "a".into(), text: n.to_string() });
    }
    assert_eq!(s.log.len(), 3);
    assert!(matches!(s.log.back(), Some(Line::Message { text, .. }) if text == "9"));
}

#[test]
fn leaving_clears_the_room_and_bye_closes() {
    let room = Uuid::now_v7();
    let mut s = State::new(Uuid::new_v4());
    s.apply(Down::Reply { req: 1, body: ReplyBody::Joined { room: info(room, "g", 1), members: vec![] } });
    s.apply(Down::Reply { req: 2, body: ReplyBody::Left { room } });
    assert!(s.room.is_none());
    s.apply(Down::Bye { reason: ByeReason::PingTimeout });
    assert!(s.closed.as_deref().unwrap().contains("생존 확인"));
}
