use super::*;
use crate::line::{decode, encode};

fn round_trip<T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug>(value: T) {
    let bytes = encode(&value);
    assert_eq!(bytes.last(), Some(&b'\n'));
    assert_eq!(bytes.iter().filter(|b| **b == b'\n').count(), 1, "one frame is one line");
    let back: T = decode(&bytes).unwrap();
    assert_eq!(back, value);
}

#[test]
fn every_up_frame_round_trips() {
    let client = Uuid::new_v4();
    let room = Uuid::now_v7();
    for frame in [
        Up::Hello { version: 1, client },
        Up::List { req: 1 },
        Up::Create { req: 2, title: "general\nchat".into(), card: "앨리스".into() },
        Up::Join { req: 3, room, card: "bob".into() },
        Up::Leave { req: 4 },
        Up::Say { req: 5, text: "line one\nline two".into(), card: "bob".into() },
        Up::Pong { round: 9 },
        Up::Bye,
    ] {
        round_trip(frame);
    }
}

#[test]
fn every_down_frame_round_trips() {
    let client = Uuid::new_v4();
    let room = Uuid::now_v7();
    let info = RoomInfo { id: room, title: "general".into(), members: 2 };
    for frame in [
        Down::Welcome { client, epoch: Uuid::new_v4(), rev: 3, rooms: vec![info.clone()], liveness: Liveness { interval_ms: 5000, misses: 3 } },
        Down::Reply { req: 1, body: ReplyBody::Rooms { rev: 3, rooms: vec![info.clone()] } },
        Down::Reply { req: 2, body: ReplyBody::Joined { room: info.clone(), members: vec![MemberCard { client, card: "a".into() }] } },
        Down::Reply { req: 3, body: ReplyBody::Left { room } },
        Down::Reply { req: 4, body: ReplyBody::Sent },
        Down::Error { req: 5, code: ErrorCode::NoSuchRoom, message: "no".into() },
        Down::Lobby { rev: 4, change: LobbyChange::Upsert { room: info.clone() } },
        Down::Lobby { rev: 5, change: LobbyChange::Remove { room } },
        Down::Presence { room, client, card: "a".into(), kind: PresenceKind::Joined },
        Down::Presence { room, client, card: "a".into(), kind: PresenceKind::Left { reason: LeaveReason::PingTimeout } },
        Down::Message { room, from: client, card: "a".into(), text: "hi".into() },
        Down::Ping { round: 7, epoch: Uuid::new_v4() },
        Down::Bye { reason: ByeReason::Restarted },
        Down::Bye { reason: ByeReason::Superseded },
    ] {
        round_trip(frame);
    }
}

#[test]
fn the_wire_shape_is_tagged_snake_case() {
    let text = String::from_utf8(encode(&Up::Pong { round: 3 })).unwrap();
    assert_eq!(text, "{\"t\":\"pong\",\"round\":3}\n");
    let text = String::from_utf8(encode(&Down::Presence { room: Uuid::nil(), client: Uuid::nil(), card: String::new(), kind: PresenceKind::Left { reason: LeaveReason::PingTimeout } })).unwrap();
    assert!(text.contains("\"kind\":{\"kind\":\"left\",\"reason\":\"ping_timeout\"}"), "{text}");
}

#[test]
fn an_unknown_tag_is_an_error_not_a_default() {
    assert!(decode::<Up>(b"{\"t\":\"shout\"}").is_err());
    assert!(decode::<Up>(b"not json").is_err());
}
