//! What the end-to-end tests share: the real `chat-server` process (and a real
//! `ruvent-server` for remote mode), and a test client on the same
//! `chat_client::net` connection the TUI uses.

#![allow(dead_code)]

use chat_client::net::{self, Connection, Event, Options, Tasks};
use chat_protocol::{Down, ReplyBody, RoomInfo, Up, Uuid};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Generous: a broken test fails instead of hanging.
pub const WAIT: Duration = Duration::from_secs(15);

/// The liveness rule the scenarios run with: fast, so eviction takes about a second.
pub const INTERVAL_MS: u64 = 200;
pub const MISSES: u32 = 2;

pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("chat-e2e-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A child process killed when dropped.
pub struct Proc {
    pub child: Child,
    pub log: PathBuf,
}

impl Proc {
    /// A hard kill: the process dies without saying anything.
    pub fn kill(&mut self) {
        if let Ok(Some(_)) = self.child.try_wait() {
            return;
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    pub fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        self.kill();
    }
}

pub struct ChatProc {
    pub proc: Proc,
    pub addr: String,
}

/// The default scenario configuration (embedded engine, fast liveness).
pub fn embedded_config() -> serde_json::Value {
    serde_json::json!({ "liveness": { "interval_ms": INTERVAL_MS, "misses": MISSES } })
}

/// Starts `chat-server --config <file> --listen 127.0.0.1:0` and waits for its `LISTENING` line.
pub fn start_chat(name: &str, config: serde_json::Value, env: &[(&str, &str)]) -> ChatProc {
    let dir = scratch(name);
    let config_path = dir.join("chat.json");
    std::fs::write(&config_path, serde_json::to_vec_pretty(&config).unwrap()).unwrap();
    let log = dir.join("chat-server.log");
    let err = std::fs::File::create(&log).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_chat-server"));
    command.args(["--config", config_path.to_str().unwrap(), "--listen", "127.0.0.1:0"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(err);
    for (k, v) in env {
        command.env(k, v);
    }
    let mut child = command.spawn().expect("start chat-server");
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(addr) = line.strip_prefix("LISTENING ") {
                let _ = tx.send(addr.to_owned());
            }
        }
    });
    let proc = Proc { child, log };
    let addr = rx.recv_timeout(WAIT).unwrap_or_else(|_| panic!("chat-server did not print LISTENING; log:\n{}", proc.log_text()));
    ChatProc { proc, addr }
}

/// The ruvent checkout next to this one.
pub fn ruvent_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../ruvent").canonicalize().expect("../ruvent next to this repository")
}

/// The `ruvent-server` binary: `RUVENT_SERVER_BIN`, or built (release) in the ruvent checkout once per test run.
pub fn ruvent_server_bin() -> PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        if let Ok(path) = std::env::var("RUVENT_SERVER_BIN") {
            return PathBuf::from(path);
        }
        let root = ruvent_root();
        let status = Command::new(env!("CARGO"))
            .args(["build", "--release", "-p", "ruvent-server", "--manifest-path"])
            .arg(root.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(root.join("target"))
            .status()
            .expect("cargo build ruvent-server");
        assert!(status.success(), "building ruvent-server failed");
        root.join("target").join("release").join(format!("ruvent-server{}", std::env::consts::EXE_SUFFIX))
    })
    .clone()
}

pub const RUVENT_TOKEN: &str = "chat-e2e-token";

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// A volatile `ruvent-server` on a free port, one credential with every method the chat server uses.
pub fn start_ruvent(name: &str) -> (Proc, String) {
    let dir = scratch(name);
    let addr = format!("127.0.0.1:{}", free_port());
    let config = serde_json::json!({
        "listen": addr,
        "credentials": [{
            "name": "chat",
            "token": RUVENT_TOKEN,
            "methods": ["register_claimable", "register_dispatch", "claim", "complete", "delete", "subscribe", "unsubscribe"]
        }]
    });
    let config_path = dir.join("ruvent.json");
    std::fs::write(&config_path, serde_json::to_vec_pretty(&config).unwrap()).unwrap();
    let log = dir.join("ruvent-server.log");
    let out = std::fs::File::create(&log).unwrap();
    let err = out.try_clone().unwrap();
    let child = Command::new(ruvent_server_bin()).arg(&config_path).stdin(Stdio::null()).stdout(out).stderr(err).spawn().expect("start ruvent-server");
    let proc = Proc { child, log };
    let started = Instant::now();
    while std::net::TcpStream::connect(&addr).is_err() {
        assert!(started.elapsed() < WAIT, "ruvent-server did not listen; log:\n{}", proc.log_text());
        std::thread::sleep(Duration::from_millis(20));
    }
    (proc, addr)
}

pub fn remote_config(ruvent: &str) -> serde_json::Value {
    serde_json::json!({
        "events": { "mode": "remote", "servers": [ruvent], "token_env": "CHAT_EVENTS_TOKEN" },
        "liveness": { "interval_ms": INTERVAL_MS, "misses": MISSES }
    })
}

/// A test client: the TUI's connection, plus waiting helpers.
pub struct Client {
    pub id: Uuid,
    pub card: String,
    pub conn: Connection,
    events: mpsc::Receiver<Event>,
    pub tasks: Tasks,
    /// Frames received and not consumed yet (pings are dropped).
    backlog: VecDeque<Down>,
    next_req: u64,
    pub closed: Option<Option<String>>,
}

impl Client {
    pub async fn connect(addr: &str, card: &str) -> Client {
        Client::connect_as(addr, Uuid::new_v4(), card).await
    }

    /// Connects with a chosen uuid and waits for `welcome`.
    pub async fn connect_as(addr: &str, id: Uuid, card: &str) -> Client {
        let (conn, events, tasks) = net::connect(addr, id, Options::default()).await.expect("connect");
        let mut client = Client { id, card: card.into(), conn, events, tasks, backlog: VecDeque::new(), next_req: 100, closed: None };
        client.expect("welcome", |d| matches!(d, Down::Welcome { .. }).then_some(())).await;
        client
    }

    /// Connects without waiting for anything.
    pub async fn raw(addr: &str, id: Uuid) -> Client {
        let (conn, events, tasks) = net::connect(addr, id, Options::default()).await.expect("connect");
        Client { id, card: String::new(), conn, events, tasks, backlog: VecDeque::new(), next_req: 100, closed: None }
    }

    async fn next(&mut self, deadline: tokio::time::Instant) -> Option<Down> {
        loop {
            let event = tokio::time::timeout_at(deadline, self.events.recv()).await.ok()??;
            match event {
                Event::Frame(Down::Ping { .. }) => continue,
                Event::Frame(frame) => return Some(frame),
                Event::Closed(why) => {
                    self.closed = Some(why);
                    return None;
                }
            }
        }
    }

    /// The first frame (backlog first) for which `pick` gives `Some`; the others stay in the backlog.
    pub async fn expect<T>(&mut self, what: &str, pick: impl FnMut(&Down) -> Option<T>) -> T {
        self.expect_within(what, WAIT, pick).await.unwrap_or_else(|| panic!("{}: timed out waiting for {what}; backlog {:?}, closed {:?}", short(&self.id), self.backlog, self.closed))
    }

    pub async fn expect_within<T>(&mut self, _what: &str, within: Duration, mut pick: impl FnMut(&Down) -> Option<T>) -> Option<T> {
        if let Some(at) = self.backlog.iter().position(|d| pick(d).is_some()) {
            let frame = self.backlog.remove(at).unwrap();
            return pick(&frame);
        }
        let deadline = tokio::time::Instant::now() + within;
        while let Some(frame) = self.next(deadline).await {
            if let Some(value) = pick(&frame) {
                return Some(value);
            }
            self.backlog.push_back(frame);
        }
        None
    }

    /// Everything received so far (backlog included), without waiting.
    pub fn drain(&mut self) -> Vec<Down> {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Frame(Down::Ping { .. }) => {}
                Event::Frame(frame) => self.backlog.push_back(frame),
                Event::Closed(why) => self.closed = Some(why),
            }
        }
        self.backlog.drain(..).collect()
    }

    /// Waits until the connection ends; returns the frames that came first.
    pub async fn until_closed(&mut self) -> Vec<Down> {
        let deadline = tokio::time::Instant::now() + WAIT;
        while self.next(deadline).await.map(|f| self.backlog.push_back(f)).is_some() {}
        assert!(self.closed.is_some(), "{}: the connection did not end", short(&self.id));
        self.backlog.drain(..).collect()
    }

    fn req(&mut self) -> u64 {
        self.next_req += 1;
        self.next_req
    }

    /// Sends a request and waits for its answer: `Ok(body)` or `Err(error frame)`.
    pub async fn ask(&mut self, make: impl FnOnce(u64) -> Up) -> Result<ReplyBody, Down> {
        let req = self.req();
        assert!(self.conn.send_wait(make(req)).await, "send");
        self.expect("an answer", |d| match d {
            Down::Reply { req: r, body } if *r == req => Some(Ok(body.clone())),
            Down::Error { req: r, .. } if *r == req => Some(Err(d.clone())),
            _ => None,
        })
        .await
    }

    pub async fn create(&mut self, title: &str) -> (RoomInfo, Vec<Uuid>) {
        let card = self.card.clone();
        match self.ask(|req| Up::Create { req, title: title.into(), card }).await {
            Ok(ReplyBody::Joined { room, members }) => (room, members.into_iter().map(|m| m.client).collect()),
            other => panic!("create: {other:?}"),
        }
    }

    pub async fn join(&mut self, room: Uuid) -> (RoomInfo, Vec<(Uuid, String)>) {
        let card = self.card.clone();
        match self.ask(|req| Up::Join { req, room, card }).await {
            Ok(ReplyBody::Joined { room, members }) => (room, members.into_iter().map(|m| (m.client, m.card)).collect()),
            other => panic!("join: {other:?}"),
        }
    }

    pub async fn leave(&mut self) -> Uuid {
        match self.ask(|req| Up::Leave { req }).await {
            Ok(ReplyBody::Left { room }) => room,
            other => panic!("leave: {other:?}"),
        }
    }

    pub async fn say(&mut self, text: &str) {
        let card = self.card.clone();
        match self.ask(|req| Up::Say { req, text: text.into(), card }).await {
            Ok(ReplyBody::Sent) => {}
            other => panic!("say: {other:?}"),
        }
    }

    pub async fn list(&mut self) -> Vec<RoomInfo> {
        match self.ask(|req| Up::List { req }).await {
            Ok(ReplyBody::Rooms { rooms, .. }) => rooms,
            other => panic!("list: {other:?}"),
        }
    }

    /// Waits for a message with `text` in `room`; returns its sender.
    pub async fn heard(&mut self, room: Uuid, text: &str) -> Uuid {
        self.expect(&format!("message {text:?}"), |d| match d {
            Down::Message { room: r, from, text: t, .. } if *r == room && t == text => Some(*from),
            _ => None,
        })
        .await
    }
}

pub fn short(id: &Uuid) -> String {
    id.simple().to_string()[..8].to_owned()
}
