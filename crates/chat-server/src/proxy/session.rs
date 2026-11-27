//! One client connection, from `hello` to close.
//!
//! Three tasks per connection: a reader (socket → frames), a writer (queue →
//! socket) and this session loop. The loop never waits on the client: frames
//! go into a bounded queue, and a client whose queue is full is disconnected.

use super::Shared;
use super::liveness::{Tick, Watch};
use super::validate;
use super::view::{Action, Route, View};
use bytes::Bytes;
use chat_protocol::events::{COMMAND, Command, MESSAGE, Op, PING, REPLY};
use chat_protocol::line::{ReadError, decode, encode, read_line};
use chat_protocol::{ByeReason, Down, ErrorCode, LeaveReason, PROTOCOL_VERSION, ReplyBody, Up, Uuid};
use ruvent::{Channel, Envelope};
use ruvent_proxy::Member;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncWriteExt, BufReader, BufWriter};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

fn channel(id: Uuid) -> Channel {
    Channel(id.into_bytes())
}

/// What the reader hands the session.
enum Incoming {
    Frame(Up),
    Bad(String),
}

/// How a session ended, and what the directory is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// The socket closed or the client said `bye`.
    Closed,
    Evicted,
    Protocol,
    /// The client's socket queue filled.
    Slow,
    /// The fan-out detached this session's member: its buffer filled.
    Detached,
    /// The directory ended the session: the same uuid connected again.
    Superseded,
    /// A ping came from another worker instance than the one that welcomed this session.
    Restarted,
    Shutdown,
}

impl End {
    fn bye(self) -> Option<ByeReason> {
        match self {
            End::Closed | End::Superseded => None,
            End::Evicted => Some(ByeReason::PingTimeout),
            End::Protocol => Some(ByeReason::Protocol),
            End::Slow | End::Detached => Some(ByeReason::Slow),
            End::Shutdown => Some(ByeReason::Shutdown),
            End::Restarted => Some(ByeReason::Restarted),
        }
    }

    /// The `gone` reason, or `None` when the directory needs no word (it already
    /// moved on, the worker that knew the session is gone, or the proxy is
    /// stopping and the worker will notice through the missing `alive`s).
    fn gone(self) -> Option<LeaveReason> {
        match self {
            End::Closed | End::Protocol | End::Slow | End::Detached => Some(LeaveReason::Disconnected),
            End::Evicted => Some(LeaveReason::PingTimeout),
            End::Superseded | End::Restarted | End::Shutdown => None,
        }
    }
}

/// The writer side: a bounded queue of encoded lines and the task that writes them.
struct Outbox {
    tx: mpsc::Sender<Bytes>,
    writer: JoinHandle<()>,
}

impl Outbox {
    fn start(write: OwnedWriteHalf, capacity: usize) -> Outbox {
        let (tx, mut rx) = mpsc::channel::<Bytes>(capacity);
        let writer = tokio::spawn(async move {
            let mut socket = BufWriter::new(write);
            while let Some(line) = rx.recv().await {
                if socket.write_all(&line).await.is_err() {
                    return;
                }
                // Write whatever else is queued, then flush once.
                while let Ok(line) = rx.try_recv() {
                    if socket.write_all(&line).await.is_err() {
                        return;
                    }
                }
                if socket.flush().await.is_err() {
                    return;
                }
            }
            let _ = socket.shutdown().await;
        });
        Outbox { tx, writer }
    }

    /// `false`: the queue is full (or the writer died) — the client is too slow.
    fn push(&self, line: Bytes) -> bool {
        self.tx.try_send(line).is_ok()
    }

    fn frame(&self, frame: &Down) -> bool {
        self.push(Bytes::from(encode(frame)))
    }

    /// Lets the writer drain for at most `within`, then drops the socket.
    async fn close(self, within: Duration) {
        let Outbox { tx, mut writer } = self;
        drop(tx);
        if tokio::time::timeout(within, &mut writer).await.is_err() {
            writer.abort();
        }
    }
}

async fn read_frames(read: OwnedReadHalf, limit: usize, tx: mpsc::Sender<Incoming>) {
    let mut reader = BufReader::new(read);
    let mut buf = Vec::new();
    loop {
        let incoming = match read_line(&mut reader, &mut buf, limit).await {
            Ok(true) => match decode::<Up>(&buf) {
                Ok(frame) => Incoming::Frame(frame),
                Err(error) => Incoming::Bad(format!("not a frame: {error}")),
            },
            Ok(false) | Err(ReadError::Io(_)) => return,
            Err(error @ ReadError::TooLong { .. }) => Incoming::Bad(error.to_string()),
        };
        let bad = matches!(incoming, Incoming::Bad(_));
        if tx.send(incoming).await.is_err() || bad {
            return;
        }
    }
}

pub(crate) async fn run(shared: Arc<Shared>, stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    let peer = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
    let (read, write) = stream.into_split();
    let limits = shared.limits;
    let out = Outbox::start(write, limits.client_queue);
    let (tx, mut incoming) = mpsc::channel(64);
    let reader = tokio::spawn(read_frames(read, limits.frame_bytes, tx));
    let close = Duration::from_millis(limits.close_ms);

    let client = match tokio::time::timeout(Duration::from_millis(limits.hello_timeout_ms), incoming.recv()).await {
        Ok(Some(Incoming::Frame(Up::Hello { version, client }))) if version == PROTOCOL_VERSION => client,
        other => {
            let why = match other {
                Err(_) => "no hello in time".to_string(),
                Ok(None) => "closed before hello".to_string(),
                Ok(Some(Incoming::Bad(why))) => why,
                Ok(Some(Incoming::Frame(Up::Hello { version, .. }))) => format!("protocol version {version}"),
                Ok(Some(Incoming::Frame(_))) => "the first frame was not hello".to_string(),
            };
            tracing::info!(%peer, %why, "connection refused");
            out.frame(&Down::Bye { reason: ByeReason::Protocol });
            reader.abort();
            out.close(close).await;
            return;
        }
    };

    let session_id = Uuid::now_v7();
    let (member, mut events) = match open_member(&shared, session_id).await {
        Ok(opened) => opened,
        Err(why) => {
            tracing::warn!(%peer, %client, %why, "session could not subscribe");
            out.frame(&Down::Bye { reason: ByeReason::Shutdown });
            reader.abort();
            out.close(close).await;
            return;
        }
    };
    tracing::info!(%peer, %client, session = %session_id, "session opened");
    let mut shutdown = shared.shutdown.clone();
    let mut session = Session { view: View::new(session_id, Uuid::from_bytes(shared.lobby.0)), watch: None, epoch: None, shared, client, session: session_id, member, out };

    let end = if !session.command(0, Op::Hello).await {
        End::Shutdown
    } else {
        loop {
            // Biased: the session's outgoing side first. Events reaching this
            // member (pings included) are forwarded before the next client frame
            // is read, so a client sending fast waits on its own socket (TCP
            // back-pressure) instead of letting its member buffer overflow. Found
            // by the burst measurement: with a fair select, 2000 `say`s in a row
            // detached the sender.
            tokio::select! {
                biased;
                _ = shutdown.changed() => break End::Shutdown,
                event = events.recv() => match event {
                    Some(event) => if let Some(end) = session.on_event(&event).await { break end },
                    // The fan-out detached this member (its buffer filled) or stopped.
                    None => break if *session.shared.shutdown.borrow() { End::Shutdown } else { End::Detached },
                },
                frame = incoming.recv() => match frame {
                    Some(Incoming::Frame(up)) => if let Some(end) = session.on_up(up).await { break end },
                    Some(Incoming::Bad(why)) => {
                        tracing::info!(%client, %why, "protocol error");
                        break End::Protocol;
                    }
                    None => break End::Closed,
                },
            }
        }
    };

    tracing::info!(%client, session = %session_id, end = ?end, "session closed");
    if let Some(reason) = end.bye() {
        session.out.frame(&Down::Bye { reason });
    }
    if let Some(reason) = end.gone() {
        session.command(0, Op::Gone { reason }).await;
    }
    reader.abort();
    let Session { member, out, .. } = session;
    drop(member);
    out.close(close).await;
}

async fn open_member(shared: &Shared, session: Uuid) -> Result<(Member, mpsc::Receiver<Arc<Envelope>>), String> {
    let (member, events) = shared.fanout.attach().await.map_err(|e| e.to_string())?;
    member.subscribe(channel(session)).await.map_err(|e| e.to_string())?;
    member.subscribe(shared.lobby).await.map_err(|e| e.to_string())?;
    Ok((member, events))
}

struct Session {
    shared: Arc<Shared>,
    client: Uuid,
    session: Uuid,
    view: View,
    /// From the `welcome` on: the client's liveness, by the worker's `misses`.
    watch: Option<Watch>,
    /// The worker instance that welcomed this session.
    epoch: Option<Uuid>,
    member: Member,
    out: Outbox,
}

impl Session {
    /// Registers a directory command on this session's channel. `false`: the event servers refused or closed.
    async fn command(&self, req: u64, op: Op) -> bool {
        let command = Command { proxy: self.shared.proxy, client: self.client, req, op };
        match self.shared.producer.send(Envelope::claimable(channel(self.session), COMMAND, command.to_bytes())).await {
            Ok(_) => true,
            Err(error) => {
                tracing::warn!(%error, client = %self.client, "a directory command could not be registered");
                false
            }
        }
    }

    fn refuse(&self, req: u64, code: ErrorCode, message: impl Into<String>) -> Option<End> {
        if self.out.frame(&Down::Error { req, code, message: message.into() }) { None } else { Some(End::Slow) }
    }

    async fn on_up(&mut self, up: Up) -> Option<End> {
        let limits = self.shared.limits;
        match up {
            Up::Hello { .. } => Some(End::Protocol),
            Up::List { req } => (!self.command(req, Op::List).await).then_some(End::Shutdown),
            Up::Create { req, title, card } => {
                let title = match validate::title(&title, &limits).and_then(|t| validate::card(&card, &limits).map(|()| t)) {
                    Ok(title) => title,
                    Err(why) => return self.refuse(req, ErrorCode::BadRequest, why),
                };
                let room = Uuid::now_v7();
                self.enter(req, room, Op::Create { room, title, card }).await
            }
            Up::Join { req, room, card } => {
                if let Err(why) = validate::room(room).and_then(|()| validate::card(&card, &limits)) {
                    return self.refuse(req, ErrorCode::BadRequest, why);
                }
                self.enter(req, room, Op::Join { room, card }).await
            }
            Up::Leave { req } => (!self.command(req, Op::Leave).await).then_some(End::Shutdown),
            Up::Say { req, text, card } => {
                if let Err(why) = validate::text(&text, &limits).and_then(|()| validate::card(&card, &limits)) {
                    return self.refuse(req, ErrorCode::BadRequest, why);
                }
                let Some(room) = self.view.current() else {
                    return self.refuse(req, ErrorCode::NotInRoom, "not in a room");
                };
                let line = encode(&Down::Message { room, from: self.client, card, text });
                if let Err(error) = self.shared.producer.send(Envelope::dispatch(channel(room), MESSAGE, line)).await {
                    tracing::warn!(%error, "a message could not be registered");
                    return Some(End::Shutdown);
                }
                (!self.out.frame(&Down::Reply { req, body: ReplyBody::Sent })).then_some(End::Slow)
            }
            Up::Pong { round } => {
                if let Some(watch) = self.watch.as_mut() {
                    watch.pong(round);
                }
                None
            }
            Up::Bye => Some(End::Closed),
        }
    }

    async fn enter(&mut self, req: u64, room: Uuid, op: Op) -> Option<End> {
        let subscribe = match self.view.begin_enter(req, room) {
            Ok(subscribe) => subscribe,
            Err(why) => return self.refuse(req, ErrorCode::BadRequest, why),
        };
        if let Some(room) = subscribe
            && let Err(error) = self.member.subscribe(channel(room)).await
        {
            self.view.abandon_enter();
            return self.refuse(req, ErrorCode::BadRequest, format!("cannot follow that room: {error}"));
        }
        if !self.command(req, op).await {
            if let Some(Action::Unsubscribe(room)) = self.view.abandon_enter() {
                self.member.unsubscribe(channel(room)).await;
            }
            return Some(End::Shutdown);
        }
        None
    }

    /// The worker's global ping: forward it and judge the client, or notice the worker restarted.
    fn on_ping(&mut self, event: &Envelope) -> Option<End> {
        let Ok(Down::Ping { round, epoch }) = decode::<Down>(&event.payload) else { return None };
        // Before the welcome the session has no rule yet; the next round counts.
        let (Some(welcomed), Some(watch)) = (self.epoch, self.watch.as_mut()) else { return None };
        if welcomed != epoch {
            return Some(End::Restarted);
        }
        match watch.tick(round) {
            Tick::Ping(_) => (!self.out.push(event.payload.clone())).then_some(End::Slow),
            Tick::Evict => Some(End::Evicted),
            Tick::Nothing => None,
        }
    }

    async fn on_event(&mut self, event: &Envelope) -> Option<End> {
        let id = Uuid::from_bytes(event.channel.0);
        if event.event_type == PING && event.channel == self.shared.lobby {
            return self.on_ping(event);
        }
        let route = self.view.route(id, event.event_type);
        if route == Route::Drop {
            return None;
        }
        if !self.out.push(event.payload.clone()) {
            return Some(End::Slow);
        }
        if route == Route::End {
            return Some(End::Superseded);
        }
        if id == self.session && event.event_type == REPLY {
            let Ok(frame) = decode::<Down>(&event.payload) else { return None };
            if let Down::Welcome { epoch, liveness, .. } = &frame {
                self.epoch = Some(*epoch);
                self.watch = Some(Watch::new(liveness.misses));
            }
            for action in self.view.on_reply(&frame) {
                match action {
                    Action::Subscribe(room) => {
                        if let Err(error) = self.member.subscribe(channel(room)).await {
                            tracing::warn!(%error, "could not follow the joined room");
                        }
                    }
                    Action::Unsubscribe(room) => self.member.unsubscribe(channel(room)).await,
                }
            }
        }
        None
    }
}
