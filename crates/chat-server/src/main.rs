//! `chat-server [--config <file.json>] [--listen <addr>]`
//!
//! Prints `LISTENING <addr>` on stdout once clients can connect. Logs go to
//! stderr (`RUST_LOG`, default `info`). Ctrl-C says goodbye to every client and stops.

use chat_server::ChatServer;
use chat_server::config::ServerConfig;
use clap::Parser;
use std::io::Write;
use std::process::ExitCode;

#[derive(Parser)]
#[command(about = "The chat server: TCP gateway and room directory over ruvent")]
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
        Some(path) => match std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display())).and_then(|text| ServerConfig::from_json(&text)) {
            Ok(config) => config,
            Err(error) => {
                eprintln!("chat-server: {error}");
                return ExitCode::from(2);
            }
        },
        None => ServerConfig::default(),
    };
    if let Some(listen) = args.listen {
        config.listen = listen;
    }
    let server = match ChatServer::start(config, &|name| std::env::var(name).ok()).await {
        Ok(server) => server,
        Err(error) => {
            eprintln!("chat-server: {error}");
            return ExitCode::FAILURE;
        }
    };
    println!("LISTENING {}", server.local_addr());
    let _ = std::io::stdout().flush();
    let failed = tokio::select! {
        _ = tokio::signal::ctrl_c() => None,
        why = server.engine_stopped() => Some(why),
    };
    server.shutdown().await;
    match failed {
        None => ExitCode::SUCCESS,
        Some(why) => {
            eprintln!("chat-server: {why}");
            ExitCode::FAILURE
        }
    }
}
