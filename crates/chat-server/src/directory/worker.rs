//! The directory as a ruvent worker.
//!
//! It joins the `COMMAND` type (any channel), one slot: commands run one at a
//! time, and the commands of one session (one channel) arrive in the order the
//! gateway registered them. Every event a step produces goes out as a dispatch
//! follow-up of that step's completion, so a session sees the room and lobby
//! events of a step before its answer.

use super::Directory;
use chat_protocol::Uuid;
use chat_protocol::events::{COMMAND, Command};
use parking_lot::Mutex;
use ruvent::Channel;
use ruvent_client::link::Connector;
use ruvent_client::servers::Servers;
use ruvent_client::worker::{Service, Worker, WorkerConfig};
use std::sync::Arc;

pub fn start(directory: Arc<Mutex<Directory>>, connector: Arc<dyn Connector>, servers: &Servers) -> Worker {
    let service = Service::typed().slots(1).on(COMMAND, move |cx| {
        let directory = directory.clone();
        async move {
            let command = match Command::from_bytes(cx.payload()) {
                Ok(command) => command,
                Err(error) => {
                    // Not ours to retry: complete it so it does not come back.
                    tracing::warn!(%error, channel = %cx.channel(), "malformed directory command dropped");
                    return Ok(());
                }
            };
            let session = Uuid::from_bytes(cx.channel().0);
            let outs = {
                let mut directory = directory.lock();
                if command.instance != directory.instance() {
                    tracing::info!(instance = %command.instance, "a command of another chat server instance dropped");
                }
                directory.apply(session, command)
            };
            for out in outs {
                cx.emit_dispatch(Channel(out.channel.into_bytes()), out.event_type, out.payload);
            }
            Ok(())
        }
    });
    Worker::builder(connector, servers).config(WorkerConfig::default()).service(service).start()
}
