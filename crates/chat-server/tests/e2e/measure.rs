//! Measurements, not assertions: how long a message takes to reach a room's
//! members, and how long create/join take, with the worker and proxy in this
//! process and as separate processes behind a ruvent-server.
//!
//! Run: `cargo test --release -p chat-server --test e2e -- --ignored measure --nocapture`.
//! Each run prints one `MEASURE {json}` line per arrangement and writes the same JSON
//! to `target/e2e-measure/<mode>.json`. The JSON carries every knob it ran with.

use crate::support::*;
use chat_protocol::{Down, Up};
use std::time::{Duration, Instant};

const MEMBERS: usize = 20;
const PACED: usize = 200;
const BURST: usize = 2000;
const JOINS: usize = 100;

fn percentiles(mut samples: Vec<u128>) -> serde_json::Value {
    samples.sort_unstable();
    let at = |q: f64| samples[((samples.len() as f64 - 1.0) * q).round() as usize];
    serde_json::json!({ "n": samples.len(), "p50_us": at(0.5), "p90_us": at(0.9), "p99_us": at(0.99), "max_us": samples[samples.len() - 1] })
}

async fn run(mode: &str, addr: &str, ruvent_bin: Option<String>) -> serde_json::Value {
    let base = Instant::now();
    let mut members = Vec::new();
    for n in 0..MEMBERS {
        members.push(Client::connect(addr, &format!("m{n}")).await);
    }
    let (room, _) = members[0].create("measure").await;
    for member in members.iter_mut().skip(1) {
        member.join(room.id).await;
    }
    for member in members.iter_mut() {
        member.drain();
    }

    // Paced: one message at a time, the next after every member (sender included) has it.
    let mut paced = Vec::new();
    for n in 0..PACED {
        let sent = base.elapsed().as_micros();
        let text = format!("p{n}:{sent}");
        assert!(members[0].conn.send_wait(Up::Say { req: 50_000 + n as u64, text: text.clone(), card: "m0".into() }).await);
        for member in members.iter_mut() {
            member.heard(room.id, &text).await;
            paced.push(base.elapsed().as_micros() - sent);
        }
    }

    // Burst: BURST messages as fast as the sender can queue them; time until the last member has the last one.
    let started = Instant::now();
    let sender = members[0].conn.clone();
    let blast = tokio::spawn(async move {
        for n in 0..BURST {
            assert!(sender.send_wait(Up::Say { req: 60_000 + n as u64, text: format!("b{n}"), card: "m0".into() }).await);
        }
    });
    for member in members.iter_mut() {
        let mut seen = 0;
        while seen < BURST {
            member.expect("burst message", |d| matches!(d, Down::Message { text, .. } if text.starts_with('b')).then_some(())).await;
            seen += 1;
        }
    }
    blast.await.unwrap();
    let burst_ms = started.elapsed().as_secs_f64() * 1000.0;

    // Join round trips: a fresh client joins and leaves the room JOINS times.
    let mut joiner = Client::connect(addr, "joiner").await;
    let mut joins = Vec::new();
    let mut leaves = Vec::new();
    let mut creates = Vec::new();
    for _ in 0..JOINS {
        let t = Instant::now();
        joiner.join(room.id).await;
        joins.push(t.elapsed().as_micros());
        let t = Instant::now();
        joiner.leave().await;
        leaves.push(t.elapsed().as_micros());
    }
    for n in 0..JOINS {
        let t = Instant::now();
        joiner.create(&format!("c{n}")).await;
        creates.push(t.elapsed().as_micros());
    }

    serde_json::json!({
        "mode": mode,
        "build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "ruvent_server_bin": ruvent_bin,
        "members": MEMBERS,
        "liveness": { "interval_ms": INTERVAL_MS, "misses": MISSES },
        "paced_messages": PACED,
        "paced_fanout_latency": percentiles(paced),
        "burst_messages": BURST,
        "burst_all_members_ms": (burst_ms * 10.0).round() / 10.0,
        "burst_deliveries_per_s": ((BURST * MEMBERS) as f64 / (burst_ms / 1000.0)).round(),
        "join_round_trip": percentiles(joins),
        "leave_round_trip": percentiles(leaves),
        "create_round_trip": percentiles(creates),
        "note": "latency = from just before the sender queues `say` to the member's connection handing over the `message` frame; all clients and the clock are in this test process"
    })
}

fn record(result: &serde_json::Value) {
    let line = serde_json::to_string(result).unwrap();
    println!("MEASURE {line}");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/e2e-measure");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{}.json", result["mode"].as_str().unwrap())), serde_json::to_vec_pretty(result).unwrap()).unwrap();
}

/// Worker and proxy in this process over an engine in this process (SDK `Local`): no event server hop.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement; run on purpose"]
async fn measure_in_process() {
    let stack = crate::in_process::InProcess::start().await;
    let result = tokio::time::timeout(Duration::from_secs(300), run("in_process", &stack.addr, None)).await.expect("measurement finished");
    record(&result);
}

/// The deployment shape: ruvent-server, chat-worker and chat-proxy as three processes.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement; run on purpose"]
async fn measure_processes() {
    let stack = Stack::start("measure-processes");
    let bin = ruvent_server_bin().display().to_string();
    let result = tokio::time::timeout(Duration::from_secs(300), run("processes", &stack.addr(), Some(bin))).await.expect("measurement finished");
    record(&result);
}
