//! `chat [--server <addr>] [--profile <file>]` — the TUI chat client.
//!
//! The first run asks for a nickname and saves it with a new uuid in the
//! profile file (default `<config dir>/ruvent-chat/profile.json`); later runs
//! connect at once.

use chat_client::net::{self, Connection, Event, Options, Tasks};
use chat_client::profile;
use chat_client::tui::app::{App, Effect};
use chat_client::tui::ui;
use clap::Parser;
use crossterm::event::{Event as TermEvent, EventStream};
use futures_util::StreamExt;
use std::process::ExitCode;
use tokio::sync::mpsc;

#[derive(Parser)]
#[command(about = "TUI chat client")]
struct Args {
    /// The chat server.
    #[arg(long, default_value = "127.0.0.1:7600")]
    server: String,
    /// The profile file (uuid + nickname).
    #[arg(long)]
    profile: Option<std::path::PathBuf>,
}

struct Live {
    connection: Connection,
    events: mpsc::Receiver<Event>,
    tasks: Tasks,
}

async fn next_event(live: &mut Option<Live>) -> Option<Event> {
    match live {
        Some(live) => live.events.recv().await,
        None => std::future::pending().await,
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    let path = args.profile.unwrap_or_else(profile::default_path);
    let (mut app, mut effects) = App::new(args.server.clone(), path);
    let mut terminal = ratatui::init();
    let mut keys = EventStream::new();
    let mut live: Option<Live> = None;
    let mut result = ExitCode::SUCCESS;

    'run: loop {
        for effect in std::mem::take(&mut effects) {
            match effect {
                Effect::Connect(profile) => match net::connect(&app.server, profile.client, Options::default()).await {
                    Ok((connection, events, tasks)) => {
                        live = Some(Live { connection, events, tasks });
                        app.on_connected();
                    }
                    Err(error) => app.on_connect_failed(error.to_string()),
                },
                Effect::Send(frame) => {
                    if let Some(live) = &live {
                        live.connection.send(frame);
                    }
                }
                Effect::Quit => break 'run,
            }
        }
        if let Err(error) = terminal.draw(|frame| ui::draw(frame, &app)) {
            ratatui::restore();
            eprintln!("chat: {error}");
            return ExitCode::FAILURE;
        }
        tokio::select! {
            key = keys.next() => match key {
                Some(Ok(TermEvent::Key(key))) => effects = app.on_key(key),
                Some(Ok(_)) => {}
                Some(Err(_)) | None => {
                    result = ExitCode::FAILURE;
                    break 'run;
                }
            },
            event = next_event(&mut live) => match event {
                Some(event) => app.on_event(event),
                None => app.on_event(Event::Closed(None)),
            },
        }
    }
    if let Some(live) = live {
        // `bye` was queued by the quit effect: let the writer send it, briefly.
        drop(live.connection);
        live.tasks.close(std::time::Duration::from_millis(Options::default().close_ms)).await;
    }
    ratatui::restore();
    result
}
