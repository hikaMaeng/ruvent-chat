//! Where both programs' ruvent connections go.
//!
//! The programs connect to ruvent servers over TCP (`link::Tcp`). The libraries
//! take any SDK connector, so the in-process tests put an engine behind
//! `link::Local` instead; the producer, worker and fan-out code is the same.

use crate::config::Events;
use ruvent_client::link::{Connector, Tcp};
use ruvent_client::servers::Servers;
use std::sync::Arc;

/// The connector and server list for `events`. `env` looks up environment variables (the token).
pub fn connect(events: &Events, env: &dyn Fn(&str) -> Option<String>) -> Result<(Arc<dyn Connector>, Servers), String> {
    let token = env(&events.token_env).ok_or_else(|| format!("environment variable {} (the event server token) is not set", events.token_env))?;
    Ok((Arc::new(Tcp::new(token)), Servers::new(events.servers.iter().map(String::as_str))))
}
