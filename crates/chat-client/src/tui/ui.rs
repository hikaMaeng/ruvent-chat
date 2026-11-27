//! Drawing an [`App`]. Every screen is a function of the app's state alone.

use super::app::{App, Mode};
use crate::model::{Line as LogLine, name_of, short};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph};
use unicode_width::UnicodeWidthChar;

pub fn draw(frame: &mut Frame, app: &App) {
    let [header, body, footer] = Layout::vertical([Constraint::Length(1), Constraint::Min(3), Constraint::Length(2)]).areas(frame.area());
    frame.render_widget(Paragraph::new(header_line(app)).style(Style::default().add_modifier(Modifier::REVERSED)), header);
    match &app.mode {
        Mode::Nickname { input, error } => nickname(frame, body, footer, input, error.as_deref()),
        Mode::Connecting => frame.render_widget(Paragraph::new(format!("{} 에 접속하는 중…", app.server)), body),
        Mode::Ended(why) => {
            frame.render_widget(Paragraph::new(why.as_str()).block(Block::default().borders(Borders::ALL).title(" 연결 종료 ")), body);
            frame.render_widget(Paragraph::new("q · Esc · Enter: 종료"), footer);
        }
        Mode::Chat if app.in_room() => room(frame, body, footer, app),
        Mode::Chat => lobby(frame, body, footer, app),
    }
}

fn header_line(app: &App) -> String {
    match &app.profile {
        Some(p) => format!(" ruvent chat │ 서버 {} │ {} ({})", app.server, p.nickname, short(&p.client)),
        None => format!(" ruvent chat │ 서버 {}", app.server),
    }
}

fn nickname(frame: &mut Frame, body: Rect, footer: Rect, input: &str, error: Option<&str>) {
    let mut lines =
        vec![Line::from("처음 접속한다. 닉네임을 정한다."), Line::from("닉네임은 이 컴퓨터에만 저장되고, 중복을 검사하지 않는다."), Line::from(""), Line::from(format!("닉네임: {input}▏"))];
    if let Some(error) = error {
        lines.push(Line::from(Span::styled(error.to_owned(), Style::default().fg(Color::Red))));
    }
    frame.render_widget(Paragraph::new(lines).block(Block::default().borders(Borders::ALL).title(" 닉네임 ")), body);
    frame.render_widget(Paragraph::new("Enter: 저장하고 접속 · Esc: 종료"), footer);
}

fn status_line(app: &App) -> Line<'static> {
    match app.state.as_ref().and_then(|s| s.status.clone()) {
        Some(status) => Line::from(Span::styled(status, Style::default().fg(Color::Yellow))),
        None => Line::from(""),
    }
}

fn lobby(frame: &mut Frame, body: Rect, footer: Rect, app: &App) {
    let rooms = app.state.as_ref().map(|s| s.room_list()).unwrap_or_default();
    let title = format!(" 채팅방 {}개 ", rooms.len());
    if rooms.is_empty() {
        frame.render_widget(Paragraph::new("열린 방이 없다. n 키로 새 방을 연다.").block(Block::default().borders(Borders::ALL).title(title)), body);
    } else {
        let items: Vec<ListItem> = rooms.iter().map(|r| ListItem::new(format!("{}  [{}명]", r.title, r.members))).collect();
        let list = List::new(items).block(Block::default().borders(Borders::ALL).title(title)).highlight_style(Style::default().add_modifier(Modifier::REVERSED)).highlight_symbol("▶ ");
        let mut selection = ListState::default().with_selected(Some(app.selected));
        frame.render_stateful_widget(list, body, &mut selection);
    }
    let first = match &app.title_input {
        Some(title) => Line::from(format!("새 방 제목: {title}▏  (Enter: 열기 · Esc: 취소)")),
        None => status_line(app),
    };
    frame.render_widget(Paragraph::new(vec![first, Line::from("↑↓ 선택 · Enter 참가 · n 새 방 · r 새로고침 · q 종료")]), footer);
}

/// Breaks `text` into rows of at most `width` terminal columns (wide characters count two).
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(2);
    let mut rows = Vec::new();
    let mut row = String::new();
    let mut used = 0;
    for c in text.chars() {
        if c == '\n' {
            rows.push(std::mem::take(&mut row));
            used = 0;
            continue;
        }
        let w = c.width().unwrap_or(0);
        if used + w > width {
            rows.push(std::mem::take(&mut row));
            used = 0;
        }
        row.push(c);
        used += w;
    }
    rows.push(row);
    rows
}

fn room(frame: &mut Frame, body: Rect, footer: Rect, app: &App) {
    let Some(state) = app.state.as_ref() else { return };
    let Some(current) = state.room.as_ref() else { return };
    let [messages, members] = Layout::horizontal([Constraint::Min(20), Constraint::Length(24)]).areas(body);

    let inner_width = usize::from(messages.width.saturating_sub(2));
    let inner_height = usize::from(messages.height.saturating_sub(2));
    let mut rows: Vec<Line> = Vec::new();
    for line in &state.log {
        let (text, style) = match line {
            LogLine::Message { name, text, mine, .. } => (format!("{name}: {text}"), if *mine { Style::default().fg(Color::Cyan) } else { Style::default() }),
            LogLine::Notice(text) => (format!("· {text}"), Style::default().fg(Color::DarkGray)),
        };
        rows.extend(wrap(&text, inner_width).into_iter().map(|row| Line::from(Span::styled(row, style))));
    }
    let skip = rows.len().saturating_sub(inner_height);
    let shown: Vec<Line> = rows.into_iter().skip(skip).collect();
    let title = format!(" {} ", current.info.title);
    frame.render_widget(Paragraph::new(shown).block(Block::default().borders(Borders::ALL).title(title)), messages);

    let items: Vec<ListItem> = current
        .members
        .iter()
        .map(|(id, card)| {
            let name = name_of(card, id);
            if *id == state.me { ListItem::new(format!("{name} (나)")).style(Style::default().fg(Color::Cyan)) } else { ListItem::new(name) }
        })
        .collect();
    frame.render_widget(List::new(items).block(Block::default().borders(Borders::ALL).title(format!(" 참가자 {}명 ", current.members.len()))), members);

    let input = Line::from(format!("> {}▏", app.input));
    let help = match state.status.clone() {
        Some(status) => Line::from(Span::styled(status, Style::default().fg(Color::Yellow))),
        None => Line::from("Enter 보내기 · /leave 또는 Esc 나가기 · /quit 또는 Ctrl-C 종료"),
    };
    frame.render_widget(Paragraph::new(vec![input, help]), footer);
}
