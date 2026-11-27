//! What splitting the chat into processes adds: several proxies over one
//! worker, a proxy that dies, a worker that restarts, an event server shared
//! with another application's types.

use crate::support::*;
use chat_protocol::{ByeReason, Down, LeaveReason, LobbyChange, PresenceKind, Uuid};
use parking_lot::Mutex;
use ruvent::{Channel, Envelope};
use ruvent_client::link::Tcp;
use ruvent_client::producer::{Producer, ProducerConfig};
use ruvent_client::servers::Servers;
use ruvent_client::worker::{Service, Worker};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn left_of(room: Uuid, who: Uuid) -> impl FnMut(&Down) -> Option<LeaveReason> {
    move |d| match d {
        Down::Presence { room: r, client, kind: PresenceKind::Left { reason }, .. } if *r == room && *client == who => Some(*reason),
        _ => None,
    }
}

fn removed(room: Uuid) -> impl FnMut(&Down) -> Option<()> {
    move |d| matches!(d, Down::Lobby { change: LobbyChange::Remove { room: r }, .. } if *r == room).then_some(())
}

/// Clients of two proxies are in the same rooms and hear each other.
#[tokio::test(flavor = "multi_thread")]
async fn clients_of_two_proxies_share_rooms() {
    let mut stack = Stack::start("two-proxies");
    let second = stack.add_proxy();
    let mut a = Client::connect(&stack.proxies[0].addr, "a").await;
    let mut b = Client::connect(&stack.proxies[second].addr, "b").await;
    assert_eq!(b.list().await.len(), 0);
    let (room, _) = a.create("shared").await;
    let (_, members) = b.join(room.id).await;
    assert_eq!(members.len(), 2);
    a.say("from proxy 0").await;
    b.say("from proxy 1").await;
    assert_eq!(b.heard(room.id, "from proxy 0").await, a.id);
    assert_eq!(a.heard(room.id, "from proxy 1").await, b.id);
    assert_eq!(b.leave().await, room.id);
    assert_eq!(a.expect("b left", left_of(room.id, b.id)).await, LeaveReason::Left);
}

/// The same uuid connecting through another proxy ends the first connection.
#[tokio::test(flavor = "multi_thread")]
async fn the_same_uuid_on_another_proxy_ends_the_first_connection() {
    let mut stack = Stack::start("again-elsewhere");
    let second = stack.add_proxy();
    let id = Uuid::new_v4();
    let mut first = Client::connect_as(&stack.proxies[0].addr, id, "me").await;
    first.create("mine").await;
    let _second = Client::connect_as(&stack.proxies[second].addr, id, "me").await;
    assert!(first.until_closed().await.contains(&Down::Bye { reason: ByeReason::Superseded }));
}

/// A proxy that dies says nothing; the worker notices its missing `alive`s and
/// takes all its clients out of their rooms.
#[tokio::test(flavor = "multi_thread")]
async fn a_dying_proxy_takes_its_clients_out_of_their_rooms() {
    let mut stack = Stack::start("dying-proxy");
    let survivor = stack.add_proxy();
    let mut a = Client::connect(&stack.proxies[0].addr, "a").await;
    let mut alone = Client::connect(&stack.proxies[0].addr, "alone").await;
    let mut b = Client::connect(&stack.proxies[survivor].addr, "b").await;
    let (shared, _) = b.create("shared").await;
    a.join(shared.id).await;
    let (solo, _) = alone.create("solo").await;

    let killed = Instant::now();
    stack.proxies[0].proc.kill();
    assert_eq!(b.expect("a removed", left_of(shared.id, a.id)).await, LeaveReason::PingTimeout);
    let took = killed.elapsed();
    let floor = Duration::from_millis(INTERVAL_MS * u64::from(MISSES - 1));
    assert!(took >= floor, "removed after {took:?}: sooner than {MISSES} missed rounds allow");
    b.expect("solo removed", removed(solo.id)).await;
    let rooms = b.list().await;
    assert_eq!(rooms.iter().map(|r| (r.id, r.members)).collect::<Vec<_>>(), vec![(shared.id, 1)]);
    for client in [&mut a, &mut alone] {
        client.until_closed().await;
    }
}

/// A new worker instance has an empty directory: the proxies end the sessions
/// the old one welcomed (`bye{restarted}`), and new connections work.
#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_worker_ends_the_old_sessions_and_new_ones_work() {
    let mut stack = Stack::start("worker-restart");
    let mut a = Client::connect(&stack.addr(), "a").await;
    a.create("before").await;
    stack.restart_worker(1);
    assert!(a.until_closed().await.contains(&Down::Bye { reason: ByeReason::Restarted }));
    let mut c = Client::connect(&stack.addr(), "c").await;
    assert!(c.list().await.is_empty(), "the old room is gone with the old worker");
    let (room, _) = c.create("after").await;
    c.say("hello again").await;
    c.heard(room.id, "hello again").await;
}

/// apibond's worker joins types 1–3 on the same event server: it gets its own
/// events and none of the chat's, and the chat runs as usual.
#[tokio::test(flavor = "multi_thread")]
async fn the_event_server_can_be_shared_with_apibond_types() {
    let stack = Stack::start("shared-server");
    let servers = Servers::new([stack.ruvent_addr.as_str()]);
    let seen: Arc<Mutex<Vec<u16>>> = Arc::default();
    let mut service = Service::typed().slots(4);
    // apibond-wire names: CALL 1, STATUS 2, PART 3 (claimable).
    for t in [1u16, 2, 3] {
        let seen = seen.clone();
        service = service.on(t, move |cx| {
            let seen = seen.clone();
            async move {
                seen.lock().push(cx.event_type());
                Ok(())
            }
        });
    }
    let other = Worker::builder(Arc::new(Tcp::new(RUVENT_TOKEN)), &servers).service(service).start();
    let producer = Producer::start(Arc::new(Tcp::new(RUVENT_TOKEN)), &servers, ProducerConfig::default());

    let mut a = Client::connect(&stack.addr(), "a").await;
    let mut b = Client::connect(&stack.addr(), "b").await;
    let (room, _) = a.create("next to apibond").await;
    b.join(room.id).await;
    producer.send(Envelope::claimable(Channel::new(), 1, &b"call"[..])).await.unwrap();
    for n in 0..50 {
        a.say(&format!("m{n}")).await;
    }
    for n in 0..50 {
        b.heard(room.id, &format!("m{n}")).await;
    }
    let started = Instant::now();
    while seen.lock().is_empty() {
        assert!(started.elapsed() < WAIT, "the other worker never got its event");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    b.leave().await;
    a.leave().await;
    assert_eq!(*seen.lock(), vec![1], "the other worker got exactly its own event, no chat command");
    other.shutdown().await;
}

/// A proxy whose event server is not there does not start (and says why).
#[tokio::test(flavor = "multi_thread")]
async fn without_its_event_server_the_proxy_refuses_to_start() {
    let dir = scratch("no-ruvent");
    let config = serde_json::json!({ "events": { "servers": ["127.0.0.1:9"] }, "startup_timeout_ms": 500 });
    let path = dir.join("proxy.json");
    std::fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_chat-proxy")).args(["--config", path.to_str().unwrap(), "--listen", "127.0.0.1:0"]).env("CHAT_EVENTS_TOKEN", "x").output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not reachable"), "{stderr}");
}
