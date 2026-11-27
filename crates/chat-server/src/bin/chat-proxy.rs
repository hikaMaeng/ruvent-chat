//! `chat-proxy [--config <file.json>] [--listen <addr>]` — the chat server TUI clients connect to.
//!
//! Prints `LISTENING <addr>` on stdout once clients can connect. Logs go to
//! stderr (`RUST_LOG`, default `info`). Ctrl-C says goodbye to every client and stops.

use chat_server::backend;
use chat_server::config::ProxyConfig;
use chat_server::proxy::ChatProxy;
use clap::Parser;
use std::io::Write;
use std::process::ExitCode;

#[derive(Parser)]
#[command(about = "The chat proxy: the chat server TUI clients connect to")]
struct Args {
    /// A JSON configuration file. Without it every value is its default.
    #[arg(long)]
    config: Option<std::path::PathBuf>,
    /// Overrides `listen` from the configuration.
    #[arg(long)]
    listen: Option<String>,
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")))
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();
    let args = Args::parse();
    let mut config = match &args.config {
        Some(path) => match std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display())).and_then(|text| ProxyConfig::from_json(&text)) {
            Ok(config) => config,
            Err(error) => {
                eprintln!("chat-proxy: {error}");
                return ExitCode::from(2);
            }
        },
        None => ProxyConfig::default(),
    };
    if let Some(listen) = args.listen {
        config.listen = listen;
    }
    let started = match backend::connect(&config.events, &|name| std::env::var(name).ok()) {
        Ok((connector, servers)) => ChatProxy::start(&config, connector, &servers).await,
        Err(error) => Err(error),
    };
    let proxy = match started {
        Ok(proxy) => proxy,
        Err(error) => {
            eprintln!("chat-proxy: {error}");
            return ExitCode::FAILURE;
        }
    };
    println!("LISTENING {}", proxy.local_addr());
    let _ = std::io::stdout().flush();
    let _ = tokio::signal::ctrl_c().await;
    proxy.shutdown().await;
    ExitCode::SUCCESS
}
