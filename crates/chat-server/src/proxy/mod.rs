//! `chat-proxy`: the chat server as TUI clients see it. In ruvent terms it is
//! this project's proxy.
//!
//! It owns the client side entirely: the TCP listener, the line protocol, the
//! `hello`, field checks, the per-client queue, and judging its clients'
//! `pong`s. Everything else goes to the event server: room commands as
//! claimable `COMMAND`s for the chat worker, messages as `MESSAGE` dispatches.
//! It holds one producer and one `ruvent-proxy` fan-out; each session is one
//! fan-out member subscribed to its own session channel, the lobby channel and
//! its current room. One more member, the heart, follows the lobby for the
//! worker's pings and answers each with `alive{round}` so the worker knows this
//! proxy is up.
//!
//! Any number of proxies can serve one worker; rooms are shared among them.

pub mod liveness;
mod session;
pub mod validate;
pub mod view;

use crate::config::{Limits, ProxyConfig};
use chat_protocol::Down;
use chat_protocol::Uuid;
use chat_protocol::events::{COMMAND, Command, Op, PING};
use chat_protocol::line::decode;
use ruvent::{Channel, Envelope};
use ruvent_client::link::Connector;
use ruvent_client::producer::{Producer, ProducerConfig};
use ruvent_client::servers::Servers;
use ruvent_proxy::{Fanout, FanoutConfig, Upstream};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

/// What every session shares.
pub struct Shared {
    /// This proxy instance (a UUIDv7, new at every start), stamped on every command.
    pub proxy: Uuid,
    pub lobby: Channel,
    pub producer: Producer,
    pub fanout: Fanout,
    pub limits: Limits,
    pub shutdown: watch::Receiver<bool>,
}

/// A running proxy.
pub struct ChatProxy {
    addr: SocketAddr,
    proxy: Uuid,
    stop: watch::Sender<bool>,
    done: mpsc::Receiver<()>,
    accept: JoinHandle<()>,
    heart: JoinHandle<()>,
    fanout: Fanout,
    grace: Duration,
}

impl ChatProxy {
    /// Connects to the event servers behind `connector`, waits until the fan-out is up, and listens.
    pub async fn start(config: &ProxyConfig, connector: Arc<dyn Connector>, servers: &Servers) -> Result<ChatProxy, String> {
        config.validate()?;
        let proxy = Uuid::now_v7();
        let lobby = Channel(config.lobby.into_bytes());
        let producer = Producer::start(connector.clone(), servers, ProducerConfig::default());
        let fanout = Fanout::start(FanoutConfig { member_buffer: config.limits.member_buffer, ..FanoutConfig::default() }, Upstream::new(connector, servers.clone()));
        if !matches!(tokio::time::timeout(Duration::from_millis(config.startup_timeout_ms), fanout.ready()).await, Ok(true)) {
            fanout.stop().await;
            return Err(format!("the event servers were not reachable within {} ms", config.startup_timeout_ms));
        }
        let heart = heart(proxy, lobby, producer.clone(), &fanout).await?;
        let listener = TcpListener::bind(&config.listen).await.map_err(|e| format!("listen on {}: {e}", config.listen))?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let (stop, shutdown) = watch::channel(false);
        let shared = Arc::new(Shared { proxy, lobby, producer, fanout: fanout.clone(), limits: config.limits, shutdown });
        let (done_tx, done) = mpsc::channel(1);
        let accept = tokio::spawn(accept(listener, shared, done_tx));
        tracing::info!(%addr, %proxy, lobby = %config.lobby, "chat proxy started");
        Ok(ChatProxy { addr, proxy, stop, done, accept, heart, fanout, grace: Duration::from_millis(config.shutdown_grace_ms) })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn id(&self) -> Uuid {
        self.proxy
    }

    /// Says `bye{shutdown}` to every session, waits up to the grace for them, then stops.
    /// The worker removes this proxy's clients once its `alive`s stop.
    pub async fn shutdown(mut self) {
        let _ = self.stop.send(true);
        let _ = self.accept.await;
        let _ = tokio::time::timeout(self.grace, self.done.recv()).await;
        self.heart.abort();
        self.fanout.stop().await;
    }
}

/// Follows the lobby and answers every worker ping with `alive{round}` on this proxy's own channel.
async fn heart(proxy: Uuid, lobby: Channel, producer: Producer, fanout: &Fanout) -> Result<JoinHandle<()>, String> {
    let (member, mut events) = fanout.attach().await.map_err(|e| e.to_string())?;
    member.subscribe(lobby).await.map_err(|e| e.to_string())?;
    let own = Channel(proxy.into_bytes());
    Ok(tokio::spawn(async move {
        let _member = member;
        while let Some(event) = events.recv().await {
            if event.event_type != PING {
                continue;
            }
            let Ok(Down::Ping { round, .. }) = decode::<Down>(&event.payload) else { continue };
            let alive = Command { proxy, client: Uuid::nil(), req: 0, op: Op::Alive { round } };
            if let Err(error) = producer.send(Envelope::claimable(own, COMMAND, alive.to_bytes())).await {
                tracing::error!(%error, "alive could not be registered; the worker will drop this proxy's clients");
                return;
            }
        }
    }))
}

/// Accepts connections until `shutdown` turns true. Each session holds a clone
/// of `done`; the receiver sees `None` once every session has ended.
async fn accept(listener: TcpListener, shared: Arc<Shared>, done: mpsc::Sender<()>) {
    let mut shutdown = shared.shutdown.clone();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let shared = shared.clone();
                    let done = done.clone();
                    tokio::spawn(async move {
                        session::run(shared, stream).await;
                        drop(done);
                    });
                }
                Err(error) => tracing::warn!(%error, "accept"),
            },
            _ = shutdown.changed() => return,
        }
    }
}
