//! End-to-end tests: the real `chat-server` binary as a child process (and a
//! real `ruvent-server` for remote mode), clients on the TUI's own connection
//! code. `measure` is ignored by default: `cargo test -p chat-server --test e2e -- --ignored measure`.

mod in_process;
mod measure;
mod remote;
mod scenarios;
mod support;
