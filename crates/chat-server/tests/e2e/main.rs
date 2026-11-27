//! End-to-end tests: the real `ruvent-server`, `chat-worker` and
//! `chat-proxy` as child processes, clients on the TUI's own connection code.
//! `measure` is ignored by default:
//! `cargo test --release -p chat-server --test e2e -- --ignored measure --nocapture --test-threads=1`.

mod in_process;
mod measure;
mod scenarios;
mod support;
mod topology;
