//! Keys and connection events in, state and effects out.
//!
//! | mode | screen | keys |
//! | --- | --- | --- |
//! | `Nickname` | first run: choose a nickname | text, Enter saves the profile and connects, Esc quits |
//! | `Connecting` | waiting for the connection | Esc / Ctrl-C quits |
//! | `Chat`, not in a room | the room list | ↑↓ select, Enter join, `n` new room (then a title and Enter), `r` refresh, `q`/Esc quit |
//! | `Chat`, in a room | messages, members, input | text, Enter send, `/leave` or Esc leave, `/quit` quit |
//! | `Ended` | why the connection ended | any of q, Esc, Enter quits |
//!
//! Ctrl-C quits from everywhere.

use crate::model::State;
use crate::net::Event;
use crate::profile::{self, Profile};
use chat_protocol::Up;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Nickname { input: String, error: Option<String> },
    Connecting,
    Chat,
    Ended(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Connect(Profile),
    Send(Up),
    Quit,
}

pub struct App {
    pub server: String,
    pub profile_path: PathBuf,
    pub profile: Option<Profile>,
    pub mode: Mode,
    pub state: Option<State>,
    /// The selected row of the room list.
    pub selected: usize,
    /// `Some` while typing a new room's title.
    pub title_input: Option<String>,
    /// The message being typed in a room.
    pub input: String,
    next_req: u64,
}

impl App {
    /// Reads the profile. With one, the first effect is to connect; without, the nickname screen.
    pub fn new(server: String, profile_path: PathBuf) -> (App, Vec<Effect>) {
        let mut app = App { server, profile_path, profile: None, mode: Mode::Connecting, state: None, selected: 0, title_input: None, input: String::new(), next_req: 0 };
        let effects = match profile::load(&app.profile_path) {
            Ok(Some(profile)) => {
                app.profile = Some(profile.clone());
                vec![Effect::Connect(profile)]
            }
            Ok(None) => {
                app.mode = Mode::Nickname { input: String::new(), error: None };
                vec![]
            }
            Err(error) => {
                app.mode = Mode::Ended(format!("프로필을 읽을 수 없다: {error}"));
                vec![]
            }
        };
        (app, effects)
    }

    fn req(&mut self) -> u64 {
        self.next_req += 1;
        self.next_req
    }

    fn card(&self) -> String {
        self.profile.as_ref().map(|p| p.nickname.clone()).unwrap_or_default()
    }

    pub fn in_room(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.room.is_some())
    }

    /// The connection is up and `hello` is sent.
    pub fn on_connected(&mut self) {
        if let Some(profile) = &self.profile {
            self.state = Some(State::new(profile.client));
            self.mode = Mode::Chat;
        }
    }

    pub fn on_connect_failed(&mut self, why: String) {
        self.mode = Mode::Ended(format!("{} 에 접속하지 못했다: {why}", self.server));
    }

    pub fn on_event(&mut self, event: Event) {
        let Some(state) = self.state.as_mut() else { return };
        match event {
            Event::Frame(frame) => {
                state.apply(frame);
                let rooms = state.rooms.len();
                if self.selected >= rooms {
                    self.selected = rooms.saturating_sub(1);
                }
                if let Some(why) = state.closed.clone() {
                    self.mode = Mode::Ended(why);
                }
            }
            Event::Closed(why) => {
                if !matches!(self.mode, Mode::Ended(_)) {
                    self.mode = Mode::Ended(why.map(|w| format!("연결이 끊겼다: {w}")).unwrap_or_else(|| "서버가 연결을 닫았다".into()));
                }
            }
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        if key.kind != KeyEventKind::Press {
            return vec![];
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return self.quit();
        }
        match self.mode.clone() {
            Mode::Nickname { input, .. } => self.nickname_key(key, input),
            Mode::Connecting => match key.code {
                KeyCode::Esc => vec![Effect::Quit],
                _ => vec![],
            },
            Mode::Ended(_) => match key.code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => vec![Effect::Quit],
                _ => vec![],
            },
            Mode::Chat if self.in_room() => self.room_key(key),
            Mode::Chat => self.lobby_key(key),
        }
    }

    fn quit(&mut self) -> Vec<Effect> {
        if self.mode == Mode::Chat { vec![Effect::Send(Up::Bye), Effect::Quit] } else { vec![Effect::Quit] }
    }

    fn nickname_key(&mut self, key: KeyEvent, mut input: String) -> Vec<Effect> {
        match key.code {
            KeyCode::Esc => return vec![Effect::Quit],
            KeyCode::Char(c) => input.push(c),
            KeyCode::Backspace => {
                input.pop();
            }
            KeyCode::Enter => {
                let profile = match Profile::create(&input) {
                    Ok(profile) => profile,
                    Err(error) => {
                        self.mode = Mode::Nickname { input, error: Some(error) };
                        return vec![];
                    }
                };
                if let Err(error) = profile::save(&self.profile_path, &profile) {
                    self.mode = Mode::Nickname { input, error: Some(format!("저장하지 못했다: {error}")) };
                    return vec![];
                }
                self.profile = Some(profile.clone());
                self.mode = Mode::Connecting;
                return vec![Effect::Connect(profile)];
            }
            _ => {}
        }
        self.mode = Mode::Nickname { input, error: None };
        vec![]
    }

    fn lobby_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        if let Some(mut title) = self.title_input.take() {
            match key.code {
                KeyCode::Esc => {}
                KeyCode::Enter => {
                    let req = self.req();
                    return vec![Effect::Send(Up::Create { req, title, card: self.card() })];
                }
                KeyCode::Backspace => {
                    title.pop();
                    self.title_input = Some(title);
                }
                KeyCode::Char(c) => {
                    title.push(c);
                    self.title_input = Some(title);
                }
                _ => self.title_input = Some(title),
            }
            return vec![];
        }
        let rooms: Vec<_> = self.state.as_ref().map(|s| s.room_list().into_iter().map(|r| r.id).collect()).unwrap_or_default();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                if self.selected + 1 < rooms.len() {
                    self.selected += 1;
                }
            }
            KeyCode::Enter => {
                if let Some(room) = rooms.get(self.selected) {
                    let req = self.req();
                    return vec![Effect::Send(Up::Join { req, room: *room, card: self.card() })];
                }
            }
            KeyCode::Char('n') => self.title_input = Some(String::new()),
            KeyCode::Char('r') => {
                let req = self.req();
                return vec![Effect::Send(Up::List { req })];
            }
            KeyCode::Char('q') | KeyCode::Esc => return self.quit(),
            _ => {}
        }
        vec![]
    }

    fn room_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        match key.code {
            KeyCode::Esc => {
                let req = self.req();
                vec![Effect::Send(Up::Leave { req })]
            }
            KeyCode::Char(c) => {
                self.input.push(c);
                vec![]
            }
            KeyCode::Backspace => {
                self.input.pop();
                vec![]
            }
            KeyCode::Enter => {
                let text = std::mem::take(&mut self.input);
                match text.trim() {
                    "" => vec![],
                    "/leave" => {
                        let req = self.req();
                        vec![Effect::Send(Up::Leave { req })]
                    }
                    "/quit" => self.quit(),
                    _ => {
                        let req = self.req();
                        vec![Effect::Send(Up::Say { req, text, card: self.card() })]
                    }
                }
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests;
