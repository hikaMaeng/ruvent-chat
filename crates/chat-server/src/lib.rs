//! The chat server.
//!
//! ```text
//! TUI ──TCP, one JSON line per frame──► gateway (session per connection)
//!                                        │ producer: COMMAND (claimable, session channel), MESSAGE (dispatch, room channel)
//!                                        ▼
//!                                  ruvent engine (embedded) or ruvent-server (remote)
//!                                        │ COMMAND by type, one slot          ▲ REPLY/END/LOBBY/PRESENCE (dispatch follow-ups)
//!                                        ▼                                    │
//!                                  directory worker ─────────────────────────┘
//! gateway ◄── fan-out member per session: session channel + lobby channel + current room ── ruvent
//! ```
//!
//! | module | what it is |
//! | --- | --- |
//! | [`config`] | the JSON configuration and its defaults |
//! | [`backend`] | embedded engine or remote servers: the SDK connector |
//! | [`directory`] | rooms and members (pure) and the worker that runs it |
//! | [`gateway`] | the client side: listener, sessions, field checks |
//! | [`liveness`] | the global ping round and the per-client rule |

pub mod backend;
pub mod config;
pub mod directory;
pub mod gateway;
pub mod liveness;

use backend::Backend;
use chat_protocol::{Liveness, Uuid};
use config::ServerConfig;
use directory::Directory;
use gateway::Shared;
use parking_lot::Mutex;
use ruvent::Channel;
use ruvent_client::producer::{Producer, ProducerConfig};
use ruvent_client::worker::Worker;
use ruvent_proxy::{Fanout, FanoutConfig, Upstream};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

/// A running chat server.
pub struct ChatServer {
    addr: SocketAddr,
    stop: watch::Sender<bool>,
    done: mpsc::Receiver<()>,
    accept: JoinHandle<()>,
    ticker: JoinHandle<()>,
    worker: Worker,
    fanout: Fanout,
    backend: Backend,
    directory: Arc<Mutex<Directory>>,
    grace: Duration,
}

impl ChatServer {
    /// Opens the event backend, starts the directory worker and the gateway, and listens.
    /// `env` looks up environment variables.
    pub async fn start(config: ServerConfig, env: &dyn Fn(&str) -> Option<String>) -> Result<ChatServer, String> {
        config.validate()?;
        let backend = Backend::open(&config.events, env).await?;
        let instance = Uuid::new_v4();
        let lobby = Channel::new();
        let liveness = Liveness { interval_ms: config.liveness.interval_ms, misses: config.liveness.misses };
        let directory = Arc::new(Mutex::new(Directory::new(instance, Uuid::from_bytes(lobby.0), liveness)));
        let worker = directory::worker::start(directory.clone(), backend.connector.clone(), &backend.servers);
        let producer = Producer::start(backend.connector.clone(), &backend.servers, ProducerConfig::default());
        let fanout = Fanout::start(FanoutConfig { member_buffer: config.limits.member_buffer, ..FanoutConfig::default() }, Upstream::new(backend.connector.clone(), backend.servers.clone()));
        let startup = Duration::from_millis(config.startup_timeout_ms);
        if !matches!(tokio::time::timeout(startup, fanout.ready()).await, Ok(true)) {
            worker.shutdown().await;
            fanout.stop().await;
            backend.close().await;
            return Err(format!("the event servers were not reachable within {} ms", config.startup_timeout_ms));
        }
        let listener = TcpListener::bind(&config.listen).await.map_err(|e| format!("listen on {}: {e}", config.listen))?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let (rounds, ticker) = liveness::ticker(Duration::from_millis(config.liveness.interval_ms));
        let (stop, shutdown) = watch::channel(false);
        let shared = Arc::new(Shared { instance, lobby, producer, fanout: fanout.clone(), limits: config.limits, misses: config.liveness.misses, rounds, shutdown });
        let (done_tx, done) = mpsc::channel(1);
        let accept = tokio::spawn(gateway::accept(listener, shared, done_tx));
        tracing::info!(%addr, %instance, events = ?config.events, "chat server started");
        Ok(ChatServer { addr, stop, done, accept, ticker, worker, fanout, backend, directory, grace: Duration::from_millis(config.shutdown_grace_ms) })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// The directory, for tests and diagnostics.
    pub fn directory(&self) -> Arc<Mutex<Directory>> {
        self.directory.clone()
    }

    /// Resolves when the embedded engine stops on its own (never in remote mode).
    pub async fn engine_stopped(&self) -> String {
        match &self.backend.engine {
            Some(engine) => match engine.stopped().await {
                Ok(()) => "the embedded engine stopped".into(),
                Err(error) => format!("the embedded engine stopped: {error}"),
            },
            None => std::future::pending().await,
        }
    }

    /// Says `bye{shutdown}` to every session, waits up to the grace for them, then stops everything.
    pub async fn shutdown(mut self) {
        let _ = self.stop.send(true);
        let _ = self.accept.await;
        let _ = tokio::time::timeout(self.grace, self.done.recv()).await;
        self.ticker.abort();
        self.worker.shutdown().await;
        self.fanout.stop().await;
        self.backend.close().await;
    }
}
