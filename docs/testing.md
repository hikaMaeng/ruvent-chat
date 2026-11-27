# 시험

## 명령

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`cargo test --workspace`가 단위 시험과 종단 시험(`crates/chat-server/tests/e2e`)을 모두 돌린다. 종단 시험은 실제 `chat-server` 바이너리를
자식 프로세스로 띄운다. 원격 모드 시험은 옆 저장소 `../ruvent`에서 `ruvent-server`를 release로 빌드해(`RUVENT_SERVER_BIN`이 있으면 그 파일) 띄운다.
클라이언트는 TUI가 쓰는 `chat_client::net` 연결 코드 그대로다.

측정은 기본으로 돌지 않는다.

```sh
cargo test --release -p chat-server --test e2e -- --ignored measure --nocapture --test-threads=1
```

모드마다 `MEASURE {json}` 한 줄을 출력하고 같은 JSON을 `target/e2e-measure/<mode>.json`에 쓴다. JSON에 빌드 종류, 참가자 수, 생존 확인 설정,
ruvent-server 경로가 함께 들어 있다.

## 요구사항 ↔ 시험

요구사항 문장은 사용자 원문이다.

| 요구사항 | 단위 시험 | 종단 시험(`tests/e2e`) |
| --- | --- | --- |
| tui로 되어있으며 | `tui::app::tests` 전부(TestBackend 화면 검사 포함) | 없음. 아래 "확인하지 못한 것" |
| 단일 채팅 서버에 접속하면 채팅방 리스트가 뜨고 | `directory::tests::hello_answers_with_the_room_list_on_the_session_channel`, `tui::app::tests::the_lobby_lists_rooms_…` | `scenarios::connecting_shows_the_room_list_and_create_enters_the_creator_at_once` |
| 해당 채팅방에 참가할 수 있다 | `directory::tests::join_tells_the_room_and_the_lobby_…`, `gateway::view::tests::a_room_being_entered_is_subscribed_first_…` | `scenarios::two_clients_talk_both_ways_at_the_same_time`, `remote::…` |
| 채팅방 개설, 참가, 이탈 등이 지원되며 | `directory::tests::create_…`, `join_…`, `the_last_explicit_leave_removes_the_room` | `scenarios::the_last_explicit_leave_removes_the_room` |
| 채팅방 개설시 즉시 개설자는 입장되고 | `directory::tests::create_puts_the_creator_in_the_room_in_the_same_step` | `scenarios::connecting_shows_the_room_list_and_create_enters_the_creator_at_once` |
| 채팅방에 아무도 없으면 해당 채팅방은 제거된다 (명시적으로 나간 경우) | `directory::tests::the_last_explicit_leave_removes_the_room` | `scenarios::the_last_explicit_leave_removes_the_room`, `remote::…` |
| 같은 기준 (핑에 응답하지 않는 클라이언트) | `directory::tests::a_ping_timeout_takes_the_client_out_and_an_emptied_room_away` | `scenarios::a_client_that_stops_answering_pings_is_removed_and_so_is_the_room_it_empties` |
| 생존확인 핑에 응답하지 않는 클라이언트는 자동으로 방에서 나간다 | `liveness::tests` 전부 | 같은 시험(응답을 멈춘 뒤 `interval × (misses−1)` 이전에는 빠지지 않음, `bye{ping_timeout}`, 응답하는 클라이언트는 남음), `remote::…` |
| 채팅서버에 최초 접속시 닉네임을 정해야하며 | `tui::app::tests::the_first_run_asks_for_a_nickname_…`, `an_empty_nickname_is_refused_…` | 없음 |
| 채팅 클라이언트는 고유 uuid로 식별된다 | `profile::tests::every_new_profile_has_its_own_uuid_…`, `tui::app::tests::a_later_run_reuses_the_saved_identity_…` | `scenarios::the_server_tells_clients_apart_by_uuid_and_lets_nicknames_collide`, `the_same_uuid_connecting_again_ends_the_first_connection` |
| 닉네임의 중복충돌은 검사하지 않으며 클라이언트에 닉네임이 저장된다 | `profile::tests::a_saved_profile_loads_back_unchanged`, `directory::tests::the_server_tells_clients_apart_by_uuid_only_…` | `scenarios::the_server_tells_clients_apart_by_uuid_and_lets_nicknames_collide` |
| 서버는 오직 uuid로만 식별하고 닉네임은 페이로드의 일부로 | `directory::tests::the_server_tells_clients_apart_by_uuid_only_…`, `gateway::validate::tests::cards_and_texts_are_bounded_in_bytes` | 같은 종단 시험(보낸 사람은 uuid, 닉네임은 card) |
| 채팅 클라이언트는 소켓기반으로 전이중 통신이 가능하다 | 없음 | `scenarios::two_clients_talk_both_ways_at_the_same_time`(두 클라이언트가 200개씩 동시에 보내며 받음, 보낸 사람별 순서 확인) |
| 한번에 하나의 채팅방에만 참가할 수 있다 | `directory::tests::a_client_is_in_one_room_at_a_time_…`, `moving_out_of_a_shared_room_…`, `gateway::view::tests::moving_to_another_room_…` | `scenarios::entering_another_room_leaves_the_first` |

요구사항 밖이지만 정한 동작의 시험:

| 동작 | 시험 |
| --- | --- |
| 소켓이 끊기면 핑을 기다리지 않고 바로 나간다 | `scenarios::a_dropped_connection_leaves_at_once` |
| 같은 uuid 재접속은 옛 연결을 끊는다 | `directory::tests::a_second_hello_of_the_same_uuid_…`, `scenarios::the_same_uuid_connecting_again_…` |
| 잘못된 요청에는 오류로 답한다. 읽을 수 없는 프레임은 연결을 끊는다 | `scenarios::bad_requests_are_answered_and_bad_frames_end_the_connection`, `chat-protocol` 단위 시험 |
| 빠르게 보내는 클라이언트는 끊기지 않는다 | `scenarios::a_sender_flooding_the_room_stays_connected_and_every_member_gets_everything` |
| 서버가 죽으면 모든 연결이 닫힌다 / 정상 종료는 `bye{shutdown}` | `scenarios::a_killed_server_closes_every_connection`, `in_process::shutdown_says_bye_to_every_client` |
| 이벤트 서버 없이는 기동하지 않는다 | `remote::without_its_event_server_the_chat_server_refuses_to_start` |
| 이전 인스턴스의 명령, 두 번 처리된 명령 | `directory::tests::commands_of_another_instance_…`, `running_create_or_join_twice_…` |
| 세션은 단계의 방·로비 변화를 답보다 먼저 받는다 | `directory::tests::the_answer_is_the_last_event_of_every_step` |

## 측정 결과

[reports/measure-2026-11-27.txt](reports/measure-2026-11-27.txt)에서 옮겼다. release 빌드, 한 기계의 루프백, 참가자 20명, 클라이언트와 시계는 모두 시험 프로세스 안이다.
지연은 발신자가 `say`를 큐에 넣기 직전부터 참가자 연결이 `message` 프레임을 넘겨줄 때까지다.

| 항목 | 내장(embedded) | 원격(ruvent-server 프로세스) |
| --- | --- | --- |
| 메시지 팬아웃 지연 p50 / p99 / 최대(µs, 4000건) | 372 / 495 / 540 | 481 / 601 / 630 |
| 2000개 연속 전송이 20명 모두에게 닿기까지(ms) | 28.3 | 29.5 |
| `join` 왕복 p50 / p99(µs, 100건) | 503 / 623 | 918 / 1063 |
| `create` 왕복 p50 / p99(µs, 100건) | 434 / 533 | 850 / 1048 |
| `leave` 왕복 p50 / p99(µs, 100건) | 418 / 532 | 712 / 886 |

방 명령은 착수용 이벤트 → 워커 → 완료의 후속 발송으로 한 바퀴를 돌아 원격에서 내장의 두 배 가까이 걸린다. 메시지는 발송 하나라 차이가 작다.

## 측정에서 찾은 결함

처음 측정(release, 참가자 20, 발신자 하나가 2000개 연속 전송)에서 두 모드 모두 발신자가 `bye{slow}`로 끊겼다. 발신자 쪽 기록에는 `sent` 답 2000개가
모두 와 있었고 메아리 메시지는 중간에 끊겼다. 넘친 곳은 팬아웃 구성원 버퍼(`member_buffer`)라고 봤다. `sent` 답이 지나간 소켓 큐는 막히지 않았다. 세션 루프 하나가 들어오는 `say`
처리와 이벤트 전달을 함께 한다. 그런데 `select!`가 준비된 쪽을 무작위로 골라 전달이 밀렸다는 가설이다.

* 고친 것: 세션 루프를 `biased` 선택으로 바꿔 종료, 이벤트 전달, 핑, 클라이언트 프레임 순으로 본다. 이벤트를 다 넘긴 뒤에야 다음 프레임을 읽으므로 빠르게 보내는 클라이언트는 자기 소켓에서 기다린다.
* 처음 재현 시도는 가설을 확인하지 못했다. 고치기 전 코드(공정 선택)로 release 측정을 두 번 다시 돌렸는데 두 번 다 통과했다. 기본 버퍼 1024에서는 타이밍에 달린 경합이다.
* 확인: 회귀 시험의 `member_buffer`를 16으로 줄이자 공정 선택은 3회 모두 실패하고 `biased`는 3회 모두 통과했다. 이 설정을 회귀 시험에 남겼다.

## 확인하지 못한 것

* TUI를 실제 터미널에서 키로 조작하는 시험. 종단 시험은 TUI와 같은 연결 코드로 붙지만 화면과 키 처리는 `TestBackend` 단위 시험으로만 확인했다.
  손으로는 Windows 터미널에서 `chat`을 띄워 닉네임 화면과 접속 뒤 방 목록 화면이 그려지는 것까지 봤다(키 입력은 보내지 못했다).
* 원격 모드에서 이벤트 서버가 재시작되는 경우. 재접속은 ruvent SDK의 몫이고 그사이 메시지는 사라진다([constraints.md](constraints.md)).
* 여러 프로세스·여러 기계에 걸친 부하. 측정은 한 기계의 루프백이다.

## 실행 기록

| 파일 | 내용 |
| --- | --- |
| [reports/test-2026-11-27-chat.txt](reports/test-2026-11-27-chat.txt) | fmt, clippy, 전체 시험 출력. 커밋 `d14992e`: fmt·clippy 통과, 시험 76 통과·0 실패·2 무시(측정). 76 = chat-client 18 + chat-protocol 10 + chat-server 단위 34 + 종단 14 |
| [reports/measure-2026-11-27.txt](reports/measure-2026-11-27.txt) | 측정 출력(내장·원격), 실행한 ruvent-server의 sha256, TUI 손 확인 로그 |
