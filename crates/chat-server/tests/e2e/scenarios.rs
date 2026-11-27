//! The requirement, line by line, against the real programs: `ruvent-server`,
//! `chat-worker` and `chat-proxy` as child processes. `topology.rs` covers what
//! the split into processes adds (two proxies, a dying proxy, a restarted worker,
//! an event server shared with apibond's types).

use crate::support::*;
use chat_protocol::{ByeReason, Down, ErrorCode, LeaveReason, LobbyChange, PresenceKind, Up, Uuid};
use std::time::{Duration, Instant};

fn joined_of(room: Uuid, who: Uuid) -> impl FnMut(&Down) -> Option<()> {
    move |d| matches!(d, Down::Presence { room: r, client, kind: PresenceKind::Joined, .. } if *r == room && *client == who).then_some(())
}

/// The reason `who` left `room` (a `joined` presence of the same client is skipped).
fn left_of(room: Uuid, who: Uuid) -> impl FnMut(&Down) -> Option<LeaveReason> {
    move |d| match d {
        Down::Presence { room: r, client, kind: PresenceKind::Left { reason }, .. } if *r == room && *client == who => Some(*reason),
        _ => None,
    }
}

fn removed(room: Uuid) -> impl FnMut(&Down) -> Option<()> {
    move |d| matches!(d, Down::Lobby { change: LobbyChange::Remove { room: r }, .. } if *r == room).then_some(())
}

fn upserted(room: Uuid) -> impl FnMut(&Down) -> Option<u32> {
    move |d| match d {
        Down::Lobby { change: LobbyChange::Upsert { room: info }, .. } if info.id == room => Some(info.members),
        _ => None,
    }
}

/// "단일 채팅 서버에 접속하면 채팅방 리스트가 뜨고" / "채팅방 개설시 즉시 개설자는 입장되고"
#[tokio::test(flavor = "multi_thread")]
async fn connecting_shows_the_room_list_and_create_enters_the_creator_at_once() {
    let server = Stack::start("list");
    let mut watcher = Client::connect(&server.addr(), "watcher").await;
    let mut alice = Client::connect(&server.addr(), "alice").await;
    assert!(alice.list().await.is_empty());

    let (room, members) = alice.create("general").await;
    assert_eq!(room.title, "general");
    assert_eq!(members, vec![alice.id], "the creator is in the room in the answer to create");
    assert_eq!(watcher.expect("lobby upsert", upserted(room.id)).await, 1);

    // A client connecting now gets the list in its welcome.
    let (conn, mut events, _tasks) = chat_client::net::connect(&server.addr(), Uuid::new_v4(), Default::default()).await.unwrap();
    let welcome = loop {
        match events.recv().await.unwrap() {
            chat_client::net::Event::Frame(Down::Welcome { rooms, .. }) => break rooms,
            chat_client::net::Event::Frame(_) => continue,
            other => panic!("{other:?}"),
        }
    };
    drop(conn);
    assert_eq!(welcome.len(), 1);
    assert_eq!((welcome[0].id, welcome[0].members), (room.id, 1));
}

/// "채팅 클라이언트는 고유 uuid로 식별된다" / "닉네임의 중복충돌은 검사하지 않으며" /
/// "서버는 오직 uuid로만 식별하고 닉네임은 페이로드의 일부로 클라이언트가 알아서 한다"
#[tokio::test(flavor = "multi_thread")]
async fn the_server_tells_clients_apart_by_uuid_and_lets_nicknames_collide() {
    let server = Stack::start("uuid");
    let mut a = Client::connect(&server.addr(), "same").await;
    let mut b = Client::connect(&server.addr(), "same").await;
    assert_ne!(a.id, b.id);
    let (room, _) = a.create("r").await;
    let (_, members) = b.join(room.id).await;
    assert_eq!(members.len(), 2, "two members with one nickname: {members:?}");
    assert!(members.iter().all(|(_, card)| card == "same"));
    assert!(members.iter().any(|(id, _)| *id == a.id) && members.iter().any(|(id, _)| *id == b.id));
    // The nickname travels in the message payload as the sender's card; the sender is its uuid.
    b.say("hi").await;
    assert_eq!(a.heard(room.id, "hi").await, b.id);
}

/// "해당 채팅방에 참가할 수 있다" / "채팅 클라이언트는 소켓기반으로 전이중 통신이 가능하다"
#[tokio::test(flavor = "multi_thread")]
async fn two_clients_talk_both_ways_at_the_same_time() {
    const EACH: usize = 200;
    let server = Stack::start("duplex");
    let mut a = Client::connect(&server.addr(), "a").await;
    let mut b = Client::connect(&server.addr(), "b").await;
    let (room, _) = a.create("duplex").await;
    b.join(room.id).await;
    a.expect("b joined", joined_of(room.id, b.id)).await;

    // Both send while both receive: the senders run as their own tasks on the same connections.
    let spawn_sender = |conn: chat_client::net::Connection, card: &'static str| {
        tokio::spawn(async move {
            for n in 0..EACH {
                assert!(conn.send_wait(Up::Say { req: 10_000 + n as u64, text: format!("{card}-{n}"), card: card.into() }).await);
            }
        })
    };
    let sa = spawn_sender(a.conn.clone(), "a");
    let sb = spawn_sender(b.conn.clone(), "b");

    for client in [&mut a, &mut b] {
        let mut next = [0usize; 2];
        while next != [EACH, EACH] {
            let (sender, n) = client
                .expect("a message", |d| match d {
                    Down::Message { room: r, text, .. } if *r == room.id => {
                        let (who, n) = text.split_once('-')?;
                        Some((if who == "a" { 0 } else { 1 }, n.parse::<usize>().ok()?))
                    }
                    _ => None,
                })
                .await;
            assert_eq!(n, next[sender], "each sender's messages arrive in order");
            next[sender] += 1;
        }
    }
    sa.await.unwrap();
    sb.await.unwrap();
}

/// "한번에 하나의 채팅방에만 참가할 수 있다"
#[tokio::test(flavor = "multi_thread")]
async fn entering_another_room_leaves_the_first() {
    let server = Stack::start("one-room");
    let mut a = Client::connect(&server.addr(), "a").await;
    let mut b = Client::connect(&server.addr(), "b").await;
    let (general, _) = a.create("general").await;
    b.join(general.id).await;
    let (second, members) = b.create("second").await;
    assert_eq!(members, vec![b.id]);
    assert_eq!(a.expect("b left general", left_of(general.id, b.id)).await, LeaveReason::Moved);

    // b hears nothing from general any more: a says something there, then b says a marker in second.
    a.say("in general").await;
    b.say("marker").await;
    b.heard(second.id, "marker").await;
    let leaked: Vec<_> = b.drain().into_iter().filter(|d| matches!(d, Down::Message { room, .. } if *room == general.id)).collect();
    assert!(leaked.is_empty(), "{leaked:?}");

    let rooms = a.list().await;
    let count = |id: Uuid| rooms.iter().find(|r| r.id == id).map(|r| r.members);
    assert_eq!((count(general.id), count(second.id)), (Some(1), Some(1)));
}

/// "채팅방 개설, 참가, 이탈 등이 지원되며" / "채팅방에 아무도 없으면 해당 채팅방은 제거된다" (explicit leave)
#[tokio::test(flavor = "multi_thread")]
async fn the_last_explicit_leave_removes_the_room() {
    let server = Stack::start("leave");
    let mut watcher = Client::connect(&server.addr(), "watcher").await;
    let mut a = Client::connect(&server.addr(), "a").await;
    let mut b = Client::connect(&server.addr(), "b").await;
    let (room, _) = a.create("general").await;
    b.join(room.id).await;
    assert_eq!(b.leave().await, room.id);
    assert_eq!(a.expect("b left", left_of(room.id, b.id)).await, LeaveReason::Left);
    assert_eq!(a.list().await.len(), 1, "a is still there");
    a.leave().await;
    watcher.expect("room removed", removed(room.id)).await;
    assert!(watcher.list().await.is_empty());
    // Saying something now is refused: nobody is in a room.
    let card = a.card.clone();
    let refused = a.ask(|req| Up::Say { req, text: "x".into(), card }).await;
    assert!(matches!(refused, Err(Down::Error { code: ErrorCode::NotInRoom, .. })), "{refused:?}");
}

/// "생존확인 핑에 응답하지 않는 클라이언트는 자동으로 방에서 나간다" and the room it empties is removed.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_stops_answering_pings_is_removed_and_so_is_the_room_it_empties() {
    let server = Stack::start("ping");
    let mut a = Client::connect(&server.addr(), "a").await;
    let mut mute = Client::connect(&server.addr(), "mute").await;
    let mut alone = Client::connect(&server.addr(), "alone").await;
    let (shared, _) = a.create("shared").await;
    mute.join(shared.id).await;
    let (solo, _) = alone.create("solo").await;

    // Both stop answering, sockets still open; a keeps answering.
    let stopped = Instant::now();
    mute.conn.set_auto_pong(false);
    alone.conn.set_auto_pong(false);

    assert_eq!(a.expect("mute removed", left_of(shared.id, mute.id)).await, LeaveReason::PingTimeout);
    let took = stopped.elapsed();
    let floor = Duration::from_millis(INTERVAL_MS * u64::from(MISSES - 1));
    assert!(took >= floor, "removed after {took:?}, before {MISSES} pings could go unanswered");
    a.expect("solo removed", removed(solo.id)).await;

    for silent in [&mut mute, &mut alone] {
        let last = silent.until_closed().await;
        assert!(last.contains(&Down::Bye { reason: ByeReason::PingTimeout }), "{last:?}");
    }
    // The answering client is untouched.
    a.say("still here").await;
    a.heard(shared.id, "still here").await;
    let rooms = a.list().await;
    assert_eq!(rooms.iter().map(|r| (r.id, r.members)).collect::<Vec<_>>(), vec![(shared.id, 1)]);
}

/// A connection that drops without `bye` (a crash) leaves at once, without waiting for the ping.
#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_connection_leaves_at_once() {
    let server = Stack::start("drop");
    let mut a = Client::connect(&server.addr(), "a").await;
    let mut b = Client::connect(&server.addr(), "b").await;
    let (room, _) = a.create("general").await;
    b.join(room.id).await;
    let dropped = Instant::now();
    b.tasks.abort();
    assert_eq!(a.expect("b gone", left_of(room.id, b.id)).await, LeaveReason::Disconnected);
    let took = dropped.elapsed();
    assert!(took < Duration::from_millis(INTERVAL_MS * u64::from(MISSES)), "took {took:?}: that was the ping, not the close");
}

/// The same uuid connecting again ends the first connection; its room empties and goes.
#[tokio::test(flavor = "multi_thread")]
async fn the_same_uuid_connecting_again_ends_the_first_connection() {
    let server = Stack::start("again");
    let id = Uuid::new_v4();
    let mut first = Client::connect_as(&server.addr(), id, "me").await;
    let (room, _) = first.create("mine").await;
    let mut second = Client::raw(&server.addr(), id).await;
    let rooms = second.expect("welcome", |d| if let Down::Welcome { rooms, .. } = d { Some(rooms.clone()) } else { None }).await;
    assert!(rooms.iter().all(|r| r.id != room.id), "the first connection's room was emptied before the welcome: {rooms:?}");
    let last = first.until_closed().await;
    assert!(last.contains(&Down::Bye { reason: ByeReason::Superseded }), "{last:?}");
    // The second connection works.
    let (again, _) = second.create("again").await;
    assert_eq!(second.list().await.iter().map(|r| r.id).collect::<Vec<_>>(), vec![again.id]);
}

/// Requests the server refuses, and frames it cannot read.
#[tokio::test(flavor = "multi_thread")]
async fn bad_requests_are_answered_and_bad_frames_end_the_connection() {
    let server = Stack::start("errors");
    let mut a = Client::connect(&server.addr(), "a").await;
    let code = |r: Result<chat_protocol::ReplyBody, Down>| match r {
        Err(Down::Error { code, .. }) => code,
        other => panic!("{other:?}"),
    };
    assert_eq!(code(a.ask(|req| Up::Join { req, room: Uuid::now_v7(), card: String::new() }).await), ErrorCode::NoSuchRoom);
    assert_eq!(code(a.ask(|req| Up::Join { req, room: Uuid::new_v4(), card: String::new() }).await), ErrorCode::BadRequest);
    assert_eq!(code(a.ask(|req| Up::Leave { req }).await), ErrorCode::NotInRoom);
    assert_eq!(code(a.ask(|req| Up::Create { req, title: "x".repeat(65), card: String::new() }).await), ErrorCode::BadRequest);
    assert_eq!(code(a.ask(|req| Up::Create { req, title: "  ".into(), card: String::new() }).await), ErrorCode::BadRequest);

    // A raw socket: a line that is not a frame gets `bye{protocol}` and the close.
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let mut socket = tokio::net::TcpStream::connect(&server.addr()).await.unwrap();
    socket.write_all(b"hello?\n").await.unwrap();
    let mut lines = BufReader::new(socket).lines();
    let line = tokio::time::timeout(WAIT, lines.next_line()).await.unwrap().unwrap().unwrap();
    assert_eq!(chat_protocol::line::decode::<Down>(line.as_bytes()).unwrap(), Down::Bye { reason: ByeReason::Protocol });
    assert_eq!(tokio::time::timeout(WAIT, lines.next_line()).await.unwrap().unwrap(), None, "closed");
}

/// The proxy process dying is visible to every client as a closed connection.
#[tokio::test(flavor = "multi_thread")]
async fn a_killed_proxy_closes_every_connection() {
    let mut server = Stack::start("kill");
    let mut a = Client::connect(&server.addr(), "a").await;
    let mut b = Client::connect(&server.addr(), "b").await;
    server.proxies[0].proc.kill();
    a.until_closed().await;
    b.until_closed().await;
}

/// A client sending as fast as it can is slowed by its own socket, not cut off.
/// (The first burst measurement detached the sender as `slow`; see docs/testing.md.)
#[tokio::test(flavor = "multi_thread")]
async fn a_sender_flooding_the_room_stays_connected_and_every_member_gets_everything() {
    const BURST: usize = 3000;
    // A small fan-out buffer makes the race visible: with a fair select the
    // sender's own echoes overflowed it while its session read more `say`s.
    // Measured on 2026-11-27 (5 runs each): 12 → biased 5/5 pass, fair 1/5;
    // 8 → biased 2/5, fair 0/5 (the fan-out hands events over in batches, so a
    // buffer this small fills in one go whatever the session does).
    let server = Stack::start_with("flood", serde_json::json!({ "limits": { "member_buffer": 12 } }));
    let mut sender = Client::connect(&server.addr(), "flood").await;
    let mut others = Vec::new();
    let (room, _) = sender.create("flood").await;
    for n in 0..3 {
        let mut c = Client::connect(&server.addr(), &format!("o{n}")).await;
        c.join(room.id).await;
        others.push(c);
    }
    let conn = sender.conn.clone();
    let blast = tokio::spawn(async move {
        for n in 0..BURST {
            assert!(conn.send_wait(Up::Say { req: 70_000 + n as u64, text: format!("f{n}"), card: "flood".into() }).await);
        }
    });
    for client in std::iter::once(&mut sender).chain(others.iter_mut()) {
        for n in 0..BURST {
            let text = format!("f{n}");
            client.expect("flood message", |d| matches!(d, Down::Message { text: t, .. } if *t == text).then_some(())).await;
        }
        assert!(client.closed.is_none());
    }
    blast.await.unwrap();
    sender.say("after the flood").await;
}
