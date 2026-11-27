//! One full-duplex connection to the chat server.
//!
//! A reader task turns socket lines into [`Event`]s and a writer task writes
//! queued frames; neither waits for the other, so the server's frames arrive
//! while the client is sending. The reader answers `ping` with `pong` itself
//! (unless [`Options::auto_pong`] is off), so a busy UI never looks dead.

use chat_protocol::line::{decode, encode, read_line};
use chat_protocol::{Down, PROTOCOL_VERSION, Up, Uuid};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::{AsyncWriteExt, BufReader, BufWriter};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Answer `ping` automatically. Off only to imitate a client that stopped answering.
    pub auto_pong: bool,
    /// Longest server frame accepted, in bytes.
    pub frame_bytes: usize,
    /// Frames queued toward the server.
    pub send_queue: usize,
    /// Events queued toward the application. When full, the reader stops reading the socket.
    pub event_queue: usize,
    /// How long a clean close waits for the queued frames (the last `bye`) to be written.
    pub close_ms: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options { auto_pong: true, frame_bytes: 1 << 20, send_queue: 256, event_queue: 4096, close_ms: 500 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Frame(Down),
    /// The connection ended; `Some` says why when it was not a clean close.
    Closed(Option<String>),
}

/// The sending half. Dropping it (and every clone) closes the connection's write side.
#[derive(Clone)]
pub struct Connection {
    tx: mpsc::Sender<Up>,
    auto_pong: Arc<AtomicBool>,
}

pub struct Tasks {
    reader: JoinHandle<()>,
    writer: JoinHandle<()>,
}

impl Tasks {
    /// Drops the socket at once (a crash, as far as the server can tell).
    pub fn abort(&self) {
        self.reader.abort();
        self.writer.abort();
    }

    /// A clean close: stops reading, lets the writer send what is queued (for at
    /// most `within`), then closes. Every [`Connection`] clone must be dropped first.
    pub async fn close(self, within: std::time::Duration) {
        // The reader holds a sender for its automatic pongs; it must go for the writer to finish.
        self.reader.abort();
        let mut writer = self.writer;
        if tokio::time::timeout(within, &mut writer).await.is_err() {
            writer.abort();
        }
    }
}

/// Connects and sends `hello`. The first event should be `welcome`.
pub async fn connect(addr: &str, client: Uuid, options: Options) -> io::Result<(Connection, mpsc::Receiver<Event>, Tasks)> {
    let stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;
    let (read, write) = stream.into_split();
    let (tx, mut outgoing) = mpsc::channel::<Up>(options.send_queue.max(1));
    let (events_tx, events) = mpsc::channel(options.event_queue.max(1));

    let writer = tokio::spawn(async move {
        let mut socket = BufWriter::new(write);
        while let Some(frame) = outgoing.recv().await {
            if socket.write_all(&encode(&frame)).await.is_err() {
                return;
            }
            while let Ok(frame) = outgoing.try_recv() {
                if socket.write_all(&encode(&frame)).await.is_err() {
                    return;
                }
            }
            if socket.flush().await.is_err() {
                return;
            }
        }
        let _ = socket.shutdown().await;
    });

    let pong = tx.clone();
    let auto_pong = Arc::new(AtomicBool::new(options.auto_pong));
    let answering = auto_pong.clone();
    let reader = tokio::spawn(async move {
        let mut reader = BufReader::new(read);
        let mut buf = Vec::new();
        let why = loop {
            match read_line(&mut reader, &mut buf, options.frame_bytes).await {
                Ok(true) => match decode::<Down>(&buf) {
                    Ok(frame) => {
                        if let (true, Down::Ping { round, .. }) = (answering.load(Ordering::Relaxed), &frame) {
                            let _ = pong.try_send(Up::Pong { round: *round });
                        }
                        if events_tx.send(Event::Frame(frame)).await.is_err() {
                            return;
                        }
                    }
                    Err(error) => break Some(format!("a frame the client cannot read: {error}")),
                },
                Ok(false) => break None,
                Err(error) => break Some(error.to_string()),
            }
        };
        drop(pong);
        let _ = events_tx.send(Event::Closed(why)).await;
    });

    let connection = Connection { tx, auto_pong };
    connection.send(Up::Hello { version: PROTOCOL_VERSION, client });
    Ok((connection, events, Tasks { reader, writer }))
}

impl Connection {
    /// Queues a frame. `false`: the queue is full or the connection is gone.
    pub fn send(&self, frame: Up) -> bool {
        self.tx.try_send(frame).is_ok()
    }

    /// Turns the automatic `pong` on or off from now on (off imitates a client
    /// that hangs with its socket still open).
    pub fn set_auto_pong(&self, on: bool) {
        self.auto_pong.store(on, Ordering::Relaxed);
    }

    /// Queues a frame, waiting while the queue is full.
    pub async fn send_wait(&self, frame: Up) -> bool {
        self.tx.send(frame).await.is_ok()
    }
}
