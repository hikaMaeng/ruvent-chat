//! The chat server's configuration: one JSON file, every key optional.
//!
//! Every number that changes behaviour is a field here with its default; the
//! code has no other thresholds.

use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    /// Where TUI clients connect. Port 0 picks a free port (the binary prints it).
    pub listen: String,
    pub events: Events,
    pub liveness: LivenessConfig,
    pub limits: Limits,
    /// How long start waits for the event servers (remote mode) before giving up.
    pub startup_timeout_ms: u64,
    /// How long a shutdown waits for sessions to say goodbye.
    pub shutdown_grace_ms: u64,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig { listen: "127.0.0.1:7600".into(), events: Events::Embedded, liveness: LivenessConfig::default(), limits: Limits::default(), startup_timeout_ms: 10_000, shutdown_grace_ms: 5_000 }
    }
}

/// Where the event server is.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Events {
    /// A volatile ruvent engine in this process (the default).
    Embedded,
    /// ruvent servers over TCP. The token is read from the environment variable `token_env`.
    Remote {
        servers: Vec<String>,
        #[serde(default = "default_token_env")]
        token_env: String,
    },
}

fn default_token_env() -> String {
    "CHAT_EVENTS_TOKEN".into()
}

/// The global liveness ping (requirement: a client that does not answer leaves its room).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LivenessConfig {
    /// One ping round to every connected client this often.
    pub interval_ms: u64,
    /// Rounds in a row a client may leave unanswered; at the next round it is removed.
    pub misses: u32,
}

impl Default for LivenessConfig {
    fn default() -> Self {
        LivenessConfig { interval_ms: 5_000, misses: 3 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Longest client frame (one line), in bytes.
    pub frame_bytes: usize,
    /// Longest room title, in characters.
    pub title_chars: usize,
    /// Longest card, in bytes.
    pub card_bytes: usize,
    /// Longest message text, in bytes.
    pub text_bytes: usize,
    /// How long a new connection may take to send `hello`.
    pub hello_timeout_ms: u64,
    /// Frames queued for one client's socket. A client this far behind is disconnected (`slow`).
    pub client_queue: usize,
    /// Events the fan-out holds for one session before detaching it (ruvent-proxy `member_buffer`).
    pub member_buffer: usize,
    /// How long a closing connection may take to write its last frames before the socket is dropped.
    pub close_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { frame_bytes: 64 * 1024, title_chars: 64, card_bytes: 256, text_bytes: 4096, hello_timeout_ms: 5_000, client_queue: 1024, member_buffer: 1024, close_ms: 2_000 }
    }
}

impl ServerConfig {
    pub fn from_json(text: &str) -> Result<ServerConfig, String> {
        let config: ServerConfig = serde_json::from_str(text).map_err(|e| format!("configuration: {e}"))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.liveness.interval_ms == 0 {
            return Err("liveness.interval_ms must be above 0".into());
        }
        if self.liveness.misses == 0 {
            return Err("liveness.misses must be at least 1".into());
        }
        let l = &self.limits;
        for (name, value) in [
            ("frame_bytes", l.frame_bytes),
            ("title_chars", l.title_chars),
            ("card_bytes", l.card_bytes),
            ("text_bytes", l.text_bytes),
            ("client_queue", l.client_queue),
            ("member_buffer", l.member_buffer),
        ] {
            if value == 0 {
                return Err(format!("limits.{name} must be above 0"));
            }
        }
        if l.text_bytes + l.card_bytes + 256 > l.frame_bytes {
            return Err("limits.frame_bytes must hold a say frame (text_bytes + card_bytes + 256)".into());
        }
        if let Events::Remote { servers, token_env } = &self.events {
            if servers.is_empty() {
                return Err("events.servers must list at least one server".into());
            }
            if token_env.is_empty() {
                return Err("events.token_env must name an environment variable".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_file_is_the_defaults() {
        assert_eq!(ServerConfig::from_json("{}").unwrap(), ServerConfig::default());
    }

    #[test]
    fn the_liveness_defaults_are_a_five_second_round_and_three_misses() {
        let c = ServerConfig::default();
        assert_eq!(c.liveness, LivenessConfig { interval_ms: 5_000, misses: 3 });
        assert_eq!(c.events, Events::Embedded);
    }

    #[test]
    fn remote_mode_reads_servers_and_defaults_the_token_variable() {
        let c = ServerConfig::from_json(r#"{"events":{"mode":"remote","servers":["127.0.0.1:7400"]}}"#).unwrap();
        assert_eq!(c.events, Events::Remote { servers: vec!["127.0.0.1:7400".into()], token_env: "CHAT_EVENTS_TOKEN".into() });
    }

    #[test]
    fn wrong_values_are_refused_with_the_key_named() {
        for (json, needle) in [
            (r#"{"liveness":{"misses":0}}"#, "liveness.misses"),
            (r#"{"liveness":{"interval_ms":0}}"#, "liveness.interval_ms"),
            (r#"{"limits":{"client_queue":0}}"#, "limits.client_queue"),
            (r#"{"limits":{"frame_bytes":100}}"#, "limits.frame_bytes"),
            (r#"{"events":{"mode":"remote","servers":[]}}"#, "events.servers"),
            (r#"{"listen_on":"x"}"#, "unknown field"),
        ] {
            let error = ServerConfig::from_json(json).unwrap_err();
            assert!(error.contains(needle), "{json}: {error}");
        }
    }
}
