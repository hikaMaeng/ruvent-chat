//! `chat-worker [--config <file.json>]` — the chat's worker server: rooms, members and the global ping.
//!
//! Prints `WORKING <epoch>` on stdout once it has started (the SDK keeps
//! reconnecting to the event servers on its own). Logs go to stderr
//! (`RUST_LOG`, default `info`). Ctrl-C stops it; running work finishes first.

use chat_server::backend;
use chat_server::config::WorkerConfig;
use chat_server::worker::ChatWorker;
use clap::Parser;
use std::io::Write;
use std::process::ExitCode;

#[derive(Parser)]
#[command(about = "The chat worker: room directory and global liveness ping")]
struct Args {
    /// A JSON configuration file. Without it every value is its default.
    #[arg(long)]
    config: Option<std::path::PathBuf>,
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")))
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();
    let args = Args::parse();
    let config = match &args.config {
        Some(path) => match std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display())).and_then(|text| WorkerConfig::from_json(&text)) {
            Ok(config) => config,
            Err(error) => {
                eprintln!("chat-worker: {error}");
                return ExitCode::from(2);
            }
        },
        None => WorkerConfig::default(),
    };
    let (connector, servers) = match backend::connect(&config.events, &|name| std::env::var(name).ok()) {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("chat-worker: {error}");
            return ExitCode::FAILURE;
        }
    };
    let worker = ChatWorker::start(&config, connector, &servers);
    println!("WORKING {}", worker.epoch());
    let _ = std::io::stdout().flush();
    let _ = tokio::signal::ctrl_c().await;
    worker.shutdown().await;
    ExitCode::SUCCESS
}
