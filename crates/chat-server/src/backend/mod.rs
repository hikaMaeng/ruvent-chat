//! Where the chat server's ruvent connections go.
//!
//! The SDK only swaps its connector: an engine in this process behind
//! `link::Local`, or ruvent servers over TCP behind `link::Tcp`. Everything
//! above (producer, worker, fan-out) is the same code in both modes.

use crate::config::Events;
use ruvent::{Engine, EngineConfig};
use ruvent_client::link::{Connector, Local, Tcp};
use ruvent_client::servers::Servers;
use std::sync::Arc;

pub struct Backend {
    pub connector: Arc<dyn Connector>,
    pub servers: Servers,
    /// The embedded engine, shut down with the server.
    pub engine: Option<Engine>,
}

/// The name the embedded engine is served under.
const EMBEDDED: &str = "embedded";

impl Backend {
    /// `env` looks up environment variables (the remote token).
    pub async fn open(events: &Events, env: &dyn Fn(&str) -> Option<String>) -> Result<Backend, String> {
        match events {
            Events::Embedded => {
                // Volatile: the directory lives in this process's memory, so a journal
                // would only bring back commands nobody can answer.
                let engine = Engine::volatile(EngineConfig::default()).await;
                let local = Arc::new(Local::new());
                local.insert(EMBEDDED, engine.clone());
                Ok(Backend { connector: local, servers: Servers::new([EMBEDDED]), engine: Some(engine) })
            }
            Events::Remote { servers, token_env } => {
                let token = env(token_env).ok_or_else(|| format!("environment variable {token_env} (the event server token) is not set"))?;
                Ok(Backend { connector: Arc::new(Tcp::new(token)), servers: Servers::new(servers.iter().map(String::as_str)), engine: None })
            }
        }
    }

    pub async fn close(&self) {
        if let Some(engine) = &self.engine
            && let Err(error) = engine.shutdown().await
        {
            tracing::warn!(%error, "embedded engine shutdown");
        }
    }
}
