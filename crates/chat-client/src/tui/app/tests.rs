use super::*;
use crate::tui::ui;
use chat_protocol::{Down, Liveness, MemberCard, ReplyBody, RoomInfo, Uuid};
use crossterm::event::KeyEventState;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("chat-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("profile.json")
}

fn press(code: KeyCode) -> KeyEvent {
    KeyEvent { code, modifiers: KeyModifiers::NONE, kind: KeyEventKind::Press, state: KeyEventState::NONE }
}

fn typing(app: &mut App, text: &str) -> Vec<Effect> {
    text.chars().flat_map(|c| app.on_key(press(KeyCode::Char(c)))).collect()
}

/// The screen as text, one string per row, spaces removed (wide characters leave filler cells).
fn screen(app: &App) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(80, 16)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_owned()).collect::<String>().split_whitespace().collect::<String>()).collect()
}

fn shows(app: &App, text: &str) -> bool {
    let needle: String = text.split_whitespace().collect();
    screen(app).iter().any(|row| row.contains(&needle))
}

/// A connected app: profile saved, `on_connected`, `welcome` with `rooms`.
fn connected(name: &str, rooms: Vec<RoomInfo>) -> App {
    let path = scratch(name);
    let (mut app, _) = App::new("test:1".into(), path);
    typing(&mut app, "앨리스");
    app.on_key(press(KeyCode::Enter));
    app.on_connected();
    app.on_event(Event::Frame(Down::Welcome { client: app.profile.as_ref().unwrap().client, epoch: Uuid::nil(), rev: 1, rooms, liveness: Liveness { interval_ms: 1, misses: 1 } }));
    app
}

#[test]
fn the_first_run_asks_for_a_nickname_saves_it_with_a_new_uuid_and_connects() {
    let path = scratch("first-run");
    let (mut app, effects) = App::new("test:1".into(), path.clone());
    assert!(effects.is_empty());
    assert!(matches!(app.mode, Mode::Nickname { .. }));
    assert!(shows(&app, "닉네임을 정한다"));
    typing(&mut app, "앨리스");
    assert!(shows(&app, "닉네임: 앨리스"));
    let effects = app.on_key(press(KeyCode::Enter));
    let saved = profile::load(&path).unwrap().expect("the profile is on disk");
    assert_eq!(saved.nickname, "앨리스");
    assert_eq!(effects, vec![Effect::Connect(saved.clone())]);
    assert_eq!(app.mode, Mode::Connecting);
}

#[test]
fn a_later_run_reuses_the_saved_identity_without_asking() {
    let path = scratch("second-run");
    let first = Profile::create("bob").unwrap();
    profile::save(&path, &first).unwrap();
    let (app, effects) = App::new("test:1".into(), path);
    assert_eq!(effects, vec![Effect::Connect(first.clone())]);
    assert_eq!(app.profile, Some(first));
    assert_eq!(app.mode, Mode::Connecting);
}

#[test]
fn an_empty_nickname_is_refused_on_screen_and_nothing_is_saved() {
    let path = scratch("empty-nick");
    let (mut app, _) = App::new("test:1".into(), path.clone());
    typing(&mut app, "   ");
    assert!(app.on_key(press(KeyCode::Enter)).is_empty());
    assert!(shows(&app, "닉네임이 비어 있다"));
    assert_eq!(profile::load(&path).unwrap(), None);
}

#[test]
fn the_lobby_lists_rooms_and_enter_joins_the_selected_one_with_the_nickname_as_card() {
    let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
    let mut app = connected("lobby", vec![RoomInfo { id: a, title: "general".into(), members: 2 }, RoomInfo { id: b, title: "random".into(), members: 1 }]);
    assert!(shows(&app, "채팅방 2개"));
    assert!(shows(&app, "general [2명]"));
    assert!(shows(&app, "random [1명]"));
    app.on_key(press(KeyCode::Down));
    match &app.on_key(press(KeyCode::Enter))[..] {
        [Effect::Send(Up::Join { room, card, .. })] => {
            assert_eq!(*room, b);
            assert_eq!(card, "앨리스");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn n_opens_a_title_prompt_and_enter_creates_the_room() {
    let mut app = connected("create", vec![]);
    assert!(shows(&app, "열린 방이 없다"));
    app.on_key(press(KeyCode::Char('n')));
    typing(&mut app, "새 방");
    assert!(shows(&app, "새 방 제목: 새 방"));
    match &app.on_key(press(KeyCode::Enter))[..] {
        [Effect::Send(Up::Create { title, card, .. })] => {
            assert_eq!(title, "새 방");
            assert_eq!(card, "앨리스");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(app.title_input, None);
}

#[test]
fn in_a_room_enter_says_and_slash_leave_or_esc_leaves() {
    let room = Uuid::now_v7();
    let mut app = connected("room", vec![]);
    let me = app.profile.as_ref().unwrap().client;
    app.on_event(Event::Frame(Down::Reply {
        req: 1,
        body: ReplyBody::Joined { room: RoomInfo { id: room, title: "general".into(), members: 1 }, members: vec![MemberCard { client: me, card: "앨리스".into() }] },
    }));
    assert!(app.in_room());
    assert!(shows(&app, "참가자 1명"));
    assert!(shows(&app, "앨리스 (나)"));
    typing(&mut app, "안녕");
    match &app.on_key(press(KeyCode::Enter))[..] {
        [Effect::Send(Up::Say { text, card, .. })] => assert_eq!((text.as_str(), card.as_str()), ("안녕", "앨리스")),
        other => panic!("{other:?}"),
    }
    app.on_event(Event::Frame(Down::Message { room, from: me, card: "앨리스".into(), text: "안녕".into() }));
    assert!(shows(&app, "앨리스: 안녕"));
    typing(&mut app, "/leave");
    assert!(matches!(&app.on_key(press(KeyCode::Enter))[..], [Effect::Send(Up::Leave { .. })]));
    assert!(matches!(&app.on_key(press(KeyCode::Esc))[..], [Effect::Send(Up::Leave { .. })]));
}

#[test]
fn key_releases_are_ignored_and_ctrl_c_quits_with_a_bye() {
    let mut app = connected("keys", vec![]);
    let release = KeyEvent { kind: KeyEventKind::Release, ..press(KeyCode::Char('n')) };
    assert!(app.on_key(release).is_empty());
    assert_eq!(app.title_input, None);
    let ctrl_c = KeyEvent { modifiers: KeyModifiers::CONTROL, ..press(KeyCode::Char('c')) };
    assert_eq!(app.on_key(ctrl_c), vec![Effect::Send(Up::Bye), Effect::Quit]);
}

#[test]
fn a_bye_from_the_server_ends_the_chat_with_the_reason_on_screen() {
    let mut app = connected("bye", vec![]);
    app.on_event(Event::Frame(Down::Bye { reason: chat_protocol::ByeReason::PingTimeout }));
    assert!(matches!(app.mode, Mode::Ended(_)));
    assert!(shows(&app, "생존 확인에 응답하지 않아 끊겼다"));
}

#[test]
fn long_lines_wrap_by_terminal_columns() {
    assert_eq!(ui::wrap("abcdef", 4), vec!["abcd", "ef"]);
    assert_eq!(ui::wrap("가나다", 4), vec!["가나", "다"], "wide characters take two columns");
    assert_eq!(ui::wrap("a\nb", 10), vec!["a", "b"]);
}
