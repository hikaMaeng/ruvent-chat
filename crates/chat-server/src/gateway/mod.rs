//! The gateway: this project's ruvent proxy.
//!
//! It owns the client side entirely: the TCP listener, the line protocol, the
//! `hello`, field checks, the per-client queue and the liveness ping. Toward
//! ruvent it holds one producer (directory commands, room messages) and one
//! `ruvent-proxy` fan-out; each session is one fan-out member subscribed to its
//! own session channel, the lobby channel and its current room.

mod session;
pub mod validate;
pub mod view;

use crate::config::Limits;
use chat_protocol::Uuid;
use ruvent::Channel;
use ruvent_client::producer::Producer;
use ruvent_proxy::Fanout;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};

/// What every session shares.
pub struct Shared {
    /// This server instance, stamped on every directory command.
    pub instance: Uuid,
    pub lobby: Channel,
    pub producer: Producer,
    pub fanout: Fanout,
    pub limits: Limits,
    pub misses: u32,
    /// The global liveness round.
    pub rounds: watch::Receiver<u64>,
    pub shutdown: watch::Receiver<bool>,
}

/// Accepts connections until `shutdown` turns true. Each session holds a clone
/// of `done`; the receiver sees `None` once every session has ended.
pub async fn accept(listener: TcpListener, shared: Arc<Shared>, done: mpsc::Sender<()>) {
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
