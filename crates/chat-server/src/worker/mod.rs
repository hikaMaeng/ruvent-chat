//! `chat-worker`: the chat's worker server.
//!
//! One ruvent worker service joins the `COMMAND` and `TICK` types (any channel)
//! with one slot, so commands and ticks run one at a time against the
//! [`directory::Directory`]. Every event a step produces goes out as a dispatch
//! follow-up of that step's completion, on one work connection: a session sees
//! a step's room and lobby events before its answer, and lobby revisions arrive
//! in order.
//!
//! The round timer does not touch the directory. Every `interval_ms` it
//! registers a `TICK` claimable on the worker's own channel, and the tick runs
//! in line with the commands. It is the global liveness ping of the
//! requirement, the one periodic timer of the chat.
//!
//! Run one chat worker per lobby. Two would split the commands between two
//! directories (constraints.md).

pub mod directory;

use crate::config::WorkerConfig;
use chat_protocol::events::{COMMAND, Command, TICK, Tick};
use chat_protocol::{Liveness, Uuid};
use directory::Directory;
use parking_lot::Mutex;
use ruvent::{Channel, Envelope};
use ruvent_client::link::Connector;
use ruvent_client::producer::{Producer, ProducerConfig};
use ruvent_client::servers::Servers;
use ruvent_client::worker::{Service, Worker, WorkerConfig as SdkWorkerConfig};
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;

pub struct ChatWorker {
    epoch: Uuid,
    worker: Worker,
    ticker: JoinHandle<()>,
    directory: Arc<Mutex<Directory>>,
}

fn emit(cx: &ruvent_client::worker::Context, outs: Vec<directory::Out>) {
    for out in outs {
        cx.emit_dispatch(Channel(out.channel.into_bytes()), out.event_type, out.payload);
    }
}

impl ChatWorker {
    /// Joins the event servers behind `connector` and starts the round timer.
    pub fn start(config: &WorkerConfig, connector: Arc<dyn Connector>, servers: &Servers) -> ChatWorker {
        let epoch = Uuid::new_v4();
        let liveness = Liveness { interval_ms: config.liveness.interval_ms, misses: config.liveness.misses };
        let directory = Arc::new(Mutex::new(Directory::new(epoch, config.lobby, liveness)));

        let on_command = directory.clone();
        let on_tick = directory.clone();
        let service = Service::typed()
            .slots(1)
            .on(COMMAND, move |cx| {
                let directory = on_command.clone();
                async move {
                    match Command::from_bytes(cx.payload()) {
                        Ok(command) => {
                            let session = Uuid::from_bytes(cx.channel().0);
                            let outs = directory.lock().apply(session, command);
                            emit(&cx, outs);
                        }
                        // Not ours to retry: complete it so it does not come back.
                        Err(error) => tracing::warn!(%error, channel = %cx.channel(), "malformed command dropped"),
                    }
                    Ok(())
                }
            })
            .on(TICK, move |cx| {
                let directory = on_tick.clone();
                async move {
                    match Tick::from_bytes(cx.payload()) {
                        Ok(tick) if tick.epoch == epoch => {
                            let outs = directory.lock().tick();
                            emit(&cx, outs);
                        }
                        // A tick another worker instance registered (an earlier run, or a second worker by mistake).
                        Ok(tick) => tracing::warn!(epoch = %tick.epoch, "a tick of another worker instance dropped"),
                        Err(error) => tracing::warn!(%error, "malformed tick dropped"),
                    }
                    Ok(())
                }
            });
        let worker = Worker::builder(connector.clone(), servers).config(SdkWorkerConfig::default()).service(service).start();

        let producer = Producer::start(connector, servers, ProducerConfig::default());
        let own = Channel::new();
        let interval = Duration::from_millis(config.liveness.interval_ms);
        let ticker = tokio::spawn(async move {
            let mut timer = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                timer.tick().await;
                if let Err(error) = producer.send(Envelope::claimable(own, TICK, Tick { epoch }.to_bytes())).await {
                    tracing::error!(%error, "the round tick could not be registered; the worker stops ticking");
                    return;
                }
            }
        });
        tracing::info!(%epoch, lobby = %config.lobby, "chat worker started");
        ChatWorker { epoch, worker, ticker, directory }
    }

    pub fn epoch(&self) -> Uuid {
        self.epoch
    }

    /// The directory, for tests and diagnostics.
    pub fn directory(&self) -> Arc<Mutex<Directory>> {
        self.directory.clone()
    }

    pub async fn shutdown(self) {
        self.ticker.abort();
        self.worker.shutdown().await;
    }
}
