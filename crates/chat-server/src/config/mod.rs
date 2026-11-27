//! The configurations of the two programs: one JSON file each, every key optional.
//!
//! Every number that changes behaviour is a field here with its default; the
//! code has no other thresholds.

use chat_protocol::Uuid;
use chat_protocol::events::LOBBY_CHANNEL;
use serde::Deserialize;

/// The ruvent servers both programs connect to (they may be shared with other
/// applications, apibond for one).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Events {
    pub servers: Vec<String>,
    /// The environment variable holding the event server token.
    #[serde(default = "default_token_env")]
    pub token_env: String,
}

fn default_token_env() -> String {
    "CHAT_EVENTS_TOKEN".into()
}

impl Default for Events {
    fn default() -> Self {
        Events { servers: vec!["127.0.0.1:7400".into()], token_env: default_token_env() }
    }
}

impl Events {
    fn validate(&self) -> Result<(), String> {
        if self.servers.is_empty() {
            return Err("events.servers must list at least one server".into());
        }
        if self.token_env.is_empty() {
            return Err("events.token_env must name an environment variable".into());
        }
        Ok(())
    }
}

fn check_lobby(lobby: Uuid) -> Result<(), String> {
    if lobby.get_version_num() != 7 {
        return Err("lobby must be a UUIDv7 (it is a ruvent channel)".into());
    }
    Ok(())
}

/// `chat-proxy`: the chat server TUI clients connect to.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProxyConfig {
    /// Where TUI clients connect. Port 0 picks a free port (the binary prints it).
    pub listen: String,
    pub events: Events,
    /// The lobby channel; the same value as the worker's.
    pub lobby: Uuid,
    pub limits: Limits,
    /// How long start waits for the event servers before giving up.
    pub startup_timeout_ms: u64,
    /// How long a shutdown waits for sessions to say goodbye.
    pub shutdown_grace_ms: u64,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        ProxyConfig { listen: "127.0.0.1:7600".into(), events: Events::default(), lobby: LOBBY_CHANNEL, limits: Limits::default(), startup_timeout_ms: 10_000, shutdown_grace_ms: 5_000 }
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

impl ProxyConfig {
    pub fn from_json(text: &str) -> Result<ProxyConfig, String> {
        let config: ProxyConfig = serde_json::from_str(text).map_err(|e| format!("configuration: {e}"))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.events.validate()?;
        check_lobby(self.lobby)?;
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
        Ok(())
    }
}

/// `chat-worker`: the room directory and the global liveness ping.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkerConfig {
    pub events: Events,
    /// The lobby channel; the same value as every proxy's.
    pub lobby: Uuid,
    pub liveness: LivenessConfig,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        WorkerConfig { events: Events::default(), lobby: LOBBY_CHANNEL, liveness: LivenessConfig::default() }
    }
}

/// The global liveness ping (requirement: a client that does not answer leaves its room).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LivenessConfig {
    /// One ping round, through every proxy to every client, this often.
    pub interval_ms: u64,
    /// Rounds in a row a client (judged by its proxy) or a proxy (judged by the
    /// worker) may leave unanswered; at the next round it is removed.
    pub misses: u32,
}

impl Default for LivenessConfig {
    fn default() -> Self {
        LivenessConfig { interval_ms: 5_000, misses: 3 }
    }
}

impl WorkerConfig {
    pub fn from_json(text: &str) -> Result<WorkerConfig, String> {
        let config: WorkerConfig = serde_json::from_str(text).map_err(|e| format!("configuration: {e}"))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.events.validate()?;
        check_lobby(self.lobby)?;
        if self.liveness.interval_ms == 0 {
            return Err("liveness.interval_ms must be above 0".into());
        }
        if self.liveness.misses == 0 {
            return Err("liveness.misses must be at least 1".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_files_are_the_defaults() {
        assert_eq!(ProxyConfig::from_json("{}").unwrap(), ProxyConfig::default());
        assert_eq!(WorkerConfig::from_json("{}").unwrap(), WorkerConfig::default());
    }

    #[test]
    fn the_defaults_are_a_five_second_round_three_misses_and_the_shared_lobby() {
        let w = WorkerConfig::default();
        assert_eq!(w.liveness, LivenessConfig { interval_ms: 5_000, misses: 3 });
        assert_eq!(w.lobby, LOBBY_CHANNEL);
        assert_eq!(ProxyConfig::default().lobby, LOBBY_CHANNEL);
        assert_eq!(w.events.token_env, "CHAT_EVENTS_TOKEN");
    }

    #[test]
    fn wrong_values_are_refused_with_the_key_named() {
        for (json, needle) in [
            (r#"{"limits":{"client_queue":0}}"#, "limits.client_queue"),
            (r#"{"limits":{"frame_bytes":100}}"#, "limits.frame_bytes"),
            (r#"{"events":{"servers":[]}}"#, "events.servers"),
            (r#"{"lobby":"6f9619ff-8b86-4011-b42d-00cf4fc964ff"}"#, "UUIDv7"),
            (r#"{"listen_on":"x"}"#, "unknown field"),
        ] {
            let error = ProxyConfig::from_json(json).unwrap_err();
            assert!(error.contains(needle), "{json}: {error}");
        }
        for (json, needle) in [(r#"{"liveness":{"misses":0}}"#, "liveness.misses"), (r#"{"liveness":{"interval_ms":0}}"#, "liveness.interval_ms"), (r#"{"listen":"x"}"#, "unknown field")] {
            let error = WorkerConfig::from_json(json).unwrap_err();
            assert!(error.contains(needle), "{json}: {error}");
        }
    }
}
