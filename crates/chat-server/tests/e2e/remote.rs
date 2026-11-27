//! The same chat over a real `ruvent-server` process (remote mode): three
//! processes, TCP between all of them.

use crate::support::*;
use chat_protocol::{ByeReason, Down, LeaveReason, LobbyChange, PresenceKind};

#[tokio::test(flavor = "multi_thread")]
async fn the_chat_works_the_same_over_a_ruvent_server_process() {
    let (_ruvent, ruvent_addr) = start_ruvent("remote");
    let server = start_chat("remote", remote_config(&ruvent_addr), &[("CHAT_EVENTS_TOKEN", RUVENT_TOKEN)]);
    let mut watcher = Client::connect(&server.addr, "watcher").await;
    let mut a = Client::connect(&server.addr, "a").await;
    let mut b = Client::connect(&server.addr, "b").await;
    let mut mute = Client::connect(&server.addr, "mute").await;

    let (room, members) = a.create("over tcp").await;
    assert_eq!(members, vec![a.id]);
    b.join(room.id).await;
    mute.join(room.id).await;

    // Both ways, many messages.
    for n in 0..100 {
        a.say(&format!("a{n}")).await;
        b.say(&format!("b{n}")).await;
    }
    for n in 0..100 {
        assert_eq!(b.heard(room.id, &format!("a{n}")).await, a.id);
        assert_eq!(a.heard(room.id, &format!("b{n}")).await, b.id);
    }

    // Ping timeout.
    mute.conn.set_auto_pong(false);
    let gone = a
        .expect("mute removed", |d| match d {
            Down::Presence { client, kind: PresenceKind::Left { reason }, .. } if *client == mute.id => Some(*reason),
            _ => None,
        })
        .await;
    assert_eq!(gone, LeaveReason::PingTimeout);
    assert!(mute.until_closed().await.contains(&Down::Bye { reason: ByeReason::PingTimeout }));

    // Explicit leaves empty and remove the room.
    b.leave().await;
    a.leave().await;
    watcher.expect("room removed", |d| matches!(d, Down::Lobby { change: LobbyChange::Remove { room: r }, .. } if *r == room.id).then_some(())).await;
    assert!(watcher.list().await.is_empty());

    // Requests keep working after all that (the symptom seen in apibondrust's acceptance runs was the opposite).
    let (again, _) = a.create("again").await;
    a.say("after").await;
    a.heard(again.id, "after").await;
}

/// A chat server whose event server is not there does not start (and says why).
#[tokio::test(flavor = "multi_thread")]
async fn without_its_event_server_the_chat_server_refuses_to_start() {
    let dir = scratch("no-ruvent");
    let config = serde_json::json!({
        "events": { "mode": "remote", "servers": ["127.0.0.1:9"], "token_env": "CHAT_EVENTS_TOKEN" },
        "startup_timeout_ms": 500
    });
    let path = dir.join("chat.json");
    std::fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_chat-server")).args(["--config", path.to_str().unwrap(), "--listen", "127.0.0.1:0"]).env("CHAT_EVENTS_TOKEN", "x").output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not reachable"), "{stderr}");
}
