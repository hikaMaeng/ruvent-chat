use super::*;

const LIVENESS: Liveness = Liveness { interval_ms: 5000, misses: 3 };

struct T {
    dir: Directory,
    epoch: Uuid,
    lobby: Uuid,
    /// The proxy `connect` uses.
    proxy: Uuid,
}

fn setup() -> T {
    let epoch = Uuid::new_v4();
    let lobby = Uuid::now_v7();
    T { dir: Directory::new(epoch, lobby, LIVENESS), epoch, lobby, proxy: Uuid::now_v7() }
}

/// A connected client: its uuid, its session channel and its proxy.
#[derive(Clone, Copy)]
struct C {
    id: Uuid,
    session: Uuid,
    proxy: Uuid,
}

fn frames(outs: &[Out]) -> Vec<(Uuid, u16, Down)> {
    outs.iter().map(|o| (o.channel, o.event_type, o.frame())).collect()
}

impl T {
    fn run(&mut self, c: C, req: u64, op: Op) -> Vec<(Uuid, u16, Down)> {
        let outs = self.dir.apply(c.session, Command { proxy: c.proxy, client: c.id, req, op });
        frames(&outs)
    }

    fn connect(&mut self) -> C {
        let proxy = self.proxy;
        self.connect_via(proxy)
    }

    fn connect_via(&mut self, proxy: Uuid) -> C {
        let c = C { id: Uuid::new_v4(), session: Uuid::now_v7(), proxy };
        let out = self.run(c, 0, Op::Hello);
        assert!(matches!(out.last(), Some((s, REPLY, Down::Welcome { .. })) if *s == c.session));
        c
    }

    fn create(&mut self, c: C, title: &str) -> Uuid {
        let room = Uuid::now_v7();
        let out = self.run(c, 1, Op::Create { room, title: title.into(), card: format!("card-{title}") });
        assert!(matches!(out.last(), Some((_, REPLY, Down::Reply { body: ReplyBody::Joined { .. }, .. }))), "{out:?}");
        room
    }

    fn lobby_changes(&self, out: &[(Uuid, u16, Down)]) -> Vec<(u64, LobbyChange)> {
        out.iter()
            .filter_map(|(ch, t, d)| match d {
                Down::Lobby { rev, change } if *ch == self.lobby && *t == LOBBY => Some((*rev, change.clone())),
                _ => None,
            })
            .collect()
    }
}

fn presence(out: &[(Uuid, u16, Down)]) -> Vec<(Uuid, Uuid, PresenceKind)> {
    out.iter()
        .filter_map(|(ch, t, d)| match d {
            Down::Presence { room, client, kind, .. } if *t == PRESENCE && ch == room => Some((*room, *client, kind.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn hello_answers_with_the_room_list_on_the_session_channel() {
    let mut t = setup();
    let a = t.connect();
    let room = t.create(a, "general");
    let b = C { id: Uuid::new_v4(), session: Uuid::now_v7(), proxy: t.proxy };
    let out = t.run(b, 0, Op::Hello);
    assert_eq!(out.len(), 1);
    match &out[0] {
        (session, REPLY, Down::Welcome { client, epoch, rev, rooms, liveness }) => {
            assert_eq!(*session, b.session);
            assert_eq!(*epoch, t.epoch);
            assert_eq!(*client, b.id);
            assert_eq!(*rev, 1);
            assert_eq!(rooms, &vec![RoomInfo { id: room, title: "general".into(), members: 1 }]);
            assert_eq!(*liveness, LIVENESS);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(t.dir.connected(), 2);
}

#[test]
fn create_puts_the_creator_in_the_room_in_the_same_step() {
    let mut t = setup();
    let a = t.connect();
    let room = Uuid::now_v7();
    let out = t.run(a, 7, Op::Create { room, title: "general".into(), card: "alice".into() });
    assert_eq!(t.lobby_changes(&out), vec![(1, LobbyChange::Upsert { room: RoomInfo { id: room, title: "general".into(), members: 1 } })]);
    match out.last() {
        Some((session, REPLY, Down::Reply { req: 7, body: ReplyBody::Joined { room: info, members } })) => {
            assert_eq!(*session, a.session);
            assert_eq!(info.id, room);
            assert_eq!(members, &vec![MemberCard { client: a.id, card: "alice".into() }]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(t.dir.room_of(a.id), Some(room));
    assert_eq!(t.dir.members(room), vec![a.id]);
}

#[test]
fn join_tells_the_room_and_the_lobby_and_answers_with_every_member() {
    let mut t = setup();
    let a = t.connect();
    let b = t.connect();
    let room = t.create(a, "general");
    let out = t.run(b, 2, Op::Join { room, card: "bob".into() });
    assert_eq!(presence(&out), vec![(room, b.id, PresenceKind::Joined)]);
    assert_eq!(t.lobby_changes(&out), vec![(2, LobbyChange::Upsert { room: RoomInfo { id: room, title: "general".into(), members: 2 } })]);
    match out.last() {
        Some((_, REPLY, Down::Reply { req: 2, body: ReplyBody::Joined { members, .. } })) => {
            let ids: Vec<Uuid> = members.iter().map(|m| m.client).collect();
            assert_eq!(ids.len(), 2);
            assert!(ids.contains(&a.id) && ids.contains(&b.id));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_client_is_in_one_room_at_a_time_joining_another_leaves_the_first() {
    let mut t = setup();
    let a = t.connect();
    let b = t.connect();
    let first = t.create(a, "first");
    t.run(b, 1, Op::Join { room: first, card: "b".into() });
    let second = t.create(a, "second");
    assert_eq!(t.dir.room_of(a.id), Some(second));
    assert_eq!(t.dir.members(first), vec![b.id]);
    // Joining back moves a out of `second`, which empties and removes it.
    let out = t.run(a, 3, Op::Join { room: first, card: "a".into() });
    assert!(t.lobby_changes(&out).iter().any(|(_, c)| *c == LobbyChange::Remove { room: second }));
    assert!(t.dir.rooms().iter().all(|r| r.id != second));
    assert_eq!(t.dir.members(first).len(), 2);
}

#[test]
fn moving_out_of_a_shared_room_is_announced_there_as_moved() {
    let mut t = setup();
    let a = t.connect();
    let b = t.connect();
    let first = t.create(a, "first");
    t.run(b, 1, Op::Join { room: first, card: "b".into() });
    let room = Uuid::now_v7();
    let out = t.run(b, 2, Op::Create { room, title: "second".into(), card: "b".into() });
    assert_eq!(presence(&out), vec![(first, b.id, PresenceKind::Left { reason: LeaveReason::Moved })]);
}

#[test]
fn the_last_explicit_leave_removes_the_room() {
    let mut t = setup();
    let a = t.connect();
    let b = t.connect();
    let room = t.create(a, "general");
    t.run(b, 1, Op::Join { room, card: "b".into() });
    let out = t.run(a, 2, Op::Leave);
    assert_eq!(presence(&out), vec![(room, a.id, PresenceKind::Left { reason: LeaveReason::Left })]);
    assert!(matches!(out.last(), Some((_, REPLY, Down::Reply { req: 2, body: ReplyBody::Left { room: r } })) if *r == room));
    let out = t.run(b, 3, Op::Leave);
    assert!(presence(&out).is_empty(), "nobody is left to tell");
    assert_eq!(t.lobby_changes(&out), vec![(4, LobbyChange::Remove { room })]);
    assert!(t.dir.rooms().is_empty());
    assert_eq!(t.dir.room_of(b.id), None);
}

#[test]
fn a_ping_timeout_takes_the_client_out_and_an_emptied_room_away() {
    let mut t = setup();
    let a = t.connect();
    let b = t.connect();
    let shared = t.create(a, "shared");
    t.run(b, 1, Op::Join { room: shared, card: "b".into() });
    let out = t.run(b, 0, Op::Gone { reason: LeaveReason::PingTimeout });
    assert_eq!(presence(&out), vec![(shared, b.id, PresenceKind::Left { reason: LeaveReason::PingTimeout })]);
    assert!(out.iter().all(|(ch, _, _)| *ch != b.session), "gone has no answer");
    assert_eq!(t.dir.connected(), 1);

    let alone = t.create(a, "alone");
    let out = t.run(a, 0, Op::Gone { reason: LeaveReason::PingTimeout });
    assert!(t.lobby_changes(&out).iter().any(|(_, c)| *c == LobbyChange::Remove { room: alone }));
    assert!(t.dir.rooms().is_empty(), "{:?}", t.dir.rooms());
    assert_eq!(t.dir.connected(), 0);
}

#[test]
fn a_closed_connection_is_a_leave_too() {
    let mut t = setup();
    let a = t.connect();
    let room = t.create(a, "general");
    let out = t.run(a, 0, Op::Gone { reason: LeaveReason::Disconnected });
    assert_eq!(t.lobby_changes(&out), vec![(2, LobbyChange::Remove { room })]);
}

#[test]
fn a_second_hello_of_the_same_uuid_ends_the_first_session() {
    let mut t = setup();
    let a = t.connect();
    let room = t.create(a, "general");
    let again = C { id: a.id, session: Uuid::now_v7(), proxy: Uuid::now_v7() };
    let out = t.run(again, 0, Op::Hello);
    assert!(out.iter().any(|(ch, ty, d)| *ch == a.session && *ty == END && *d == Down::Bye { reason: ByeReason::Superseded }));
    assert!(t.lobby_changes(&out).iter().any(|(_, c)| *c == LobbyChange::Remove { room }), "the room emptied");
    // The old session's commands are stale now, and its gone does not remove the new session.
    let stale = t.run(a, 5, Op::List);
    assert!(matches!(&stale[..], [(_, REPLY, Down::Error { req: 5, code: ErrorCode::Stale, .. })]));
    assert!(t.run(a, 0, Op::Gone { reason: LeaveReason::Disconnected }).is_empty());
    assert_eq!(t.dir.connected(), 1);
    let listed = t.run(again, 6, Op::List);
    assert!(matches!(&listed[..], [(_, REPLY, Down::Reply { req: 6, body: ReplyBody::Rooms { .. } })]));
}

/// A proxy answering every round as `proxy` would.
fn alive(t: &mut T, proxy: Uuid) {
    let round = t.dir.round();
    t.dir.apply(proxy, Command { proxy, client: Uuid::nil(), req: 0, op: Op::Alive { round } });
}

#[test]
fn every_tick_pings_the_lobby_with_the_round_and_the_epoch() {
    let mut t = setup();
    for round in 1..=3 {
        let out = frames(&t.dir.tick());
        assert_eq!(out, vec![(t.lobby, PING, Down::Ping { round, epoch: t.epoch })]);
    }
}

#[test]
fn a_proxy_that_stops_answering_takes_its_clients_out_and_their_empty_rooms_away() {
    let mut t = setup();
    let (live, dying) = (Uuid::now_v7(), Uuid::now_v7());
    let a = t.connect_via(live);
    let b = t.connect_via(dying);
    let c = t.connect_via(dying);
    let shared = t.create(a, "shared");
    t.run(b, 1, Op::Join { room: shared, card: "b".into() });
    let alone = t.create(c, "alone");
    // Both answer two rounds; then `dying` goes quiet.
    for _ in 0..2 {
        t.dir.tick();
        alive(&mut t, live);
        alive(&mut t, dying);
    }
    let misses = u64::from(LIVENESS.misses);
    let mut evicted = Vec::new();
    for n in 1..=misses + 1 {
        let out = frames(&t.dir.tick());
        alive(&mut t, live);
        if out.len() > 1 {
            evicted = out;
            assert_eq!(n, misses + 1, "removed at the tick after {misses} unanswered rounds");
            break;
        }
    }
    assert_eq!(presence(&evicted), vec![(shared, b.id, PresenceKind::Left { reason: LeaveReason::PingTimeout })]);
    assert!(t.lobby_changes(&evicted).iter().any(|(_, ch)| *ch == LobbyChange::Remove { room: alone }));
    assert!(matches!(evicted.last(), Some((_, PING, _))), "the ping comes after the removals");
    assert_eq!(t.dir.members(shared), vec![a.id]);
    assert_eq!(t.dir.connected(), 1);
    assert_eq!(t.dir.proxies(), 1);
}

#[test]
fn a_proxy_is_given_misses_rounds_from_when_it_was_first_seen() {
    let mut t = setup();
    for _ in 0..5 {
        t.dir.tick();
    }
    let late = t.connect_via(Uuid::now_v7());
    t.create(late, "r");
    for _ in 0..LIVENESS.misses {
        assert_eq!(t.dir.tick().len(), 1, "only the ping");
    }
    assert!(t.dir.tick().len() > 1, "silent since it was first seen: removed");
}

#[test]
fn an_answer_to_a_round_not_pinged_yet_does_not_buy_time() {
    let mut t = setup();
    let p = Uuid::now_v7();
    let c = t.connect_via(p);
    t.create(c, "r");
    t.dir.apply(p, Command { proxy: p, client: Uuid::nil(), req: 0, op: Op::Alive { round: 1_000 } });
    let mut removed_at = None;
    for n in 1..=10 {
        if t.dir.tick().len() > 1 {
            removed_at = Some(n);
            break;
        }
    }
    assert_eq!(removed_at, Some(u64::from(LIVENESS.misses) + 1));
}

#[test]
fn unknown_rooms_and_leaving_nothing_are_errors() {
    let mut t = setup();
    let a = t.connect();
    let out = t.run(a, 1, Op::Join { room: Uuid::now_v7(), card: String::new() });
    assert!(matches!(&out[..], [(_, REPLY, Down::Error { req: 1, code: ErrorCode::NoSuchRoom, .. })]));
    let out = t.run(a, 2, Op::Leave);
    assert!(matches!(&out[..], [(_, REPLY, Down::Error { req: 2, code: ErrorCode::NotInRoom, .. })]));
}

#[test]
fn running_create_or_join_twice_changes_nothing_the_second_time() {
    let mut t = setup();
    let a = t.connect();
    let b = t.connect();
    let room = Uuid::now_v7();
    let create = Op::Create { room, title: "general".into(), card: "a".into() };
    t.run(a, 1, create.clone());
    let again = t.run(a, 1, create);
    assert_eq!(again.len(), 1, "only the answer: {again:?}");
    t.run(b, 2, Op::Join { room, card: "b".into() });
    let again = t.run(b, 2, Op::Join { room, card: "b".into() });
    assert_eq!(again.len(), 1, "no second presence: {again:?}");
    assert_eq!(t.dir.members(room).len(), 2);
}

#[test]
fn the_answer_is_the_last_event_of_every_step() {
    // The gateway relies on it: whatever the step told the room and the lobby
    // reaches the session before the answer does.
    let mut t = setup();
    let a = t.connect();
    let b = t.connect();
    let first = t.create(a, "first");
    t.run(b, 1, Op::Join { room: first, card: "b".into() });
    let out = t.run(b, 2, Op::Create { room: Uuid::now_v7(), title: "second".into(), card: "b".into() });
    assert!(out.len() >= 4, "{out:?}");
    assert!(matches!(out.last(), Some((s, REPLY, _)) if *s == b.session));
    assert!(out[..out.len() - 1].iter().all(|(ch, _, _)| *ch != b.session));
}

#[test]
fn the_server_tells_clients_apart_by_uuid_only_two_equal_cards_are_two_members() {
    let mut t = setup();
    let a = t.connect();
    let b = t.connect();
    let room = Uuid::now_v7();
    t.run(a, 1, Op::Create { room, title: "general".into(), card: "same-nick".into() });
    let out = t.run(b, 2, Op::Join { room, card: "same-nick".into() });
    match out.last() {
        Some((_, REPLY, Down::Reply { body: ReplyBody::Joined { members, .. }, .. })) => {
            assert_eq!(members.len(), 2);
            assert!(members.iter().all(|m| m.card == "same-nick"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_lobby_change_raises_the_revision_by_one() {
    let mut t = setup();
    let a = t.connect();
    let b = t.connect();
    let mut revs = Vec::new();
    let room = Uuid::now_v7();
    for (c, op) in [(a, Op::Create { room, title: "r".into(), card: String::new() }), (b, Op::Join { room, card: String::new() }), (b, Op::Leave), (a, Op::Leave)] {
        let out = t.run(c, 1, op);
        revs.extend(t.lobby_changes(&out).into_iter().map(|(rev, _)| rev));
    }
    assert_eq!(revs, vec![1, 2, 3, 4]);
}
