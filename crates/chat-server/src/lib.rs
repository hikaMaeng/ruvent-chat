//! The chat's two server programs.
//!
//! ```text
//! TUI ──TCP, one JSON line per frame──► chat-proxy (any number)
//!                                         │ COMMAND (claimable, session channel), MESSAGE (dispatch, room channel), ALIVE
//!                                         ▼
//!                                   ruvent-server(s)  ◄── may be shared with apibond (types 1–199; the chat's are 1000+)
//!                                         │ COMMAND, TICK by type, one slot     ▲ REPLY/END/LOBBY/PING/PRESENCE (dispatch follow-ups)
//!                                         ▼                                     │
//!                                   chat-worker (one): directory + global ping ─┘
//! chat-proxy ◄── fan-out member per session: session channel + lobby + current room ── ruvent-server
//! ```
//!
//! | module | what it is |
//! | --- | --- |
//! | [`config`] | both programs' JSON configurations and their defaults |
//! | [`backend`] | the SDK connector for the configured event servers |
//! | [`proxy`] | `chat-proxy`: listener, sessions, field checks, client liveness, the proxy's `alive` |
//! | [`worker`] | `chat-worker`: the room directory (pure) and the service and round timer that run it |

pub mod backend;
pub mod config;
pub mod proxy;
pub mod worker;
