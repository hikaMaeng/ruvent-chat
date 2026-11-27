# 시험

## 명령

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`cargo test --workspace`가 단위 시험과 종단 시험(`crates/chat-server/tests/e2e`)을 모두 돌린다. 종단 시험은 실제 `ruvent-server`,
`chat-worker`, `chat-proxy`를 자식 프로세스로 띄운다. `ruvent-server`는 옆 저장소 `../ruvent`에서 release로 빌드한다(`RUVENT_SERVER_BIN`이
있으면 그 파일). 클라이언트는 TUI가 쓰는 `chat_client::net` 연결 코드 그대로다. `in_process.rs`만 워커와 프록시를 시험 프로세스 안에서 띄운다
(엔진은 SDK `Local`, 클라이언트 쪽은 실제 TCP).

측정은 기본으로 돌지 않는다.

```sh
cargo test --release -p chat-server --test e2e -- --ignored measure --nocapture --test-threads=1
```

배치마다 `MEASURE {json}` 한 줄을 출력하고 같은 JSON을 `target/e2e-measure/<mode>.json`에 쓴다. JSON에 빌드 종류, 참가자 수, 생존 확인 설정,
ruvent-server 경로가 함께 들어 있다.

## 요구사항 ↔ 시험

요구사항 문장은 사용자 원문이다. 종단 시험 이름 앞의 `scenarios::`, `topology::`, `in_process::`는 `tests/e2e`의 파일이다.

| 요구사항 | 단위 시험 | 종단 시험 |
| --- | --- | --- |
| tui로 되어있으며 | `tui::app::tests` 전부(TestBackend 화면 검사 포함) | 없음. 아래 "확인하지 못한 것" |
| 단일 채팅 서버에 접속하면 채팅방 리스트가 뜨고 | `worker::directory::tests::hello_answers_with_the_room_list_on_the_session_channel`, `tui::app::tests::the_lobby_lists_rooms_…` | `scenarios::connecting_shows_the_room_list_and_create_enters_the_creator_at_once` |
| 해당 채팅방에 참가할 수 있다 | `worker::directory::tests::join_tells_the_room_and_the_lobby_…`, `proxy::view::tests::a_room_being_entered_is_subscribed_first_…` | `scenarios::two_clients_talk_both_ways_at_the_same_time`, `topology::clients_of_two_proxies_share_rooms` |
| 채팅방 개설, 참가, 이탈 등이 지원되며 | `worker::directory::tests::create_…`, `join_…`, `the_last_explicit_leave_removes_the_room` | `scenarios::the_last_explicit_leave_removes_the_room` |
| 채팅방 개설시 즉시 개설자는 입장되고 | `worker::directory::tests::create_puts_the_creator_in_the_room_in_the_same_step` | `scenarios::connecting_shows_the_room_list_and_create_enters_the_creator_at_once` |
| 채팅방에 아무도 없으면 해당 채팅방은 제거된다 (명시적으로 나간 경우) | `worker::directory::tests::the_last_explicit_leave_removes_the_room` | `scenarios::the_last_explicit_leave_removes_the_room` |
| 같은 기준 (핑에 응답하지 않는 클라이언트) | `worker::directory::tests::a_ping_timeout_takes_the_client_out_and_an_emptied_room_away` | `scenarios::a_client_that_stops_answering_pings_is_removed_and_so_is_the_room_it_empties` |
| 생존확인 핑에 응답하지 않는 클라이언트는 자동으로 방에서 나간다 | `proxy::liveness::tests` 전부, `worker::directory::tests::every_tick_pings_the_lobby_…` | 같은 시험(응답을 멈춘 뒤 `interval × (misses−1)` 이전에는 빠지지 않음, `bye{ping_timeout}`, 응답하는 클라이언트는 남음) |
| 채팅서버에 최초 접속시 닉네임을 정해야하며 | `tui::app::tests::the_first_run_asks_for_a_nickname_…`, `an_empty_nickname_is_refused_…` | 없음 |
| 채팅 클라이언트는 고유 uuid로 식별된다 | `profile::tests::every_new_profile_has_its_own_uuid_…`, `tui::app::tests::a_later_run_reuses_the_saved_identity_…` | `scenarios::the_server_tells_clients_apart_by_uuid_and_lets_nicknames_collide`, `the_same_uuid_connecting_again_ends_the_first_connection`, `topology::the_same_uuid_on_another_proxy_…` |
| 닉네임의 중복충돌은 검사하지 않으며 클라이언트에 닉네임이 저장된다 | `profile::tests::a_saved_profile_loads_back_unchanged`, `worker::directory::tests::the_server_tells_clients_apart_by_uuid_only_…` | `scenarios::the_server_tells_clients_apart_by_uuid_and_lets_nicknames_collide` |
| 서버는 오직 uuid로만 식별하고 닉네임은 페이로드의 일부로 | `worker::directory::tests::the_server_tells_clients_apart_by_uuid_only_…`, `proxy::validate::tests::cards_and_texts_are_bounded_in_bytes` | 같은 종단 시험(보낸 사람은 uuid, 닉네임은 card) |
| 채팅 클라이언트는 소켓기반으로 전이중 통신이 가능하다 | 없음 | `scenarios::two_clients_talk_both_ways_at_the_same_time`(두 클라이언트가 200개씩 동시에 보내며 받음, 보낸 사람별 순서 확인) |
| 한번에 하나의 채팅방에만 참가할 수 있다 | `worker::directory::tests::a_client_is_in_one_room_at_a_time_…`, `moving_out_of_a_shared_room_…`, `proxy::view::tests::moving_to_another_room_…` | `scenarios::entering_another_room_leaves_the_first` |

### 배치 지시 ↔ 시험

두 번째 지시(사용자 원문 요약: 채팅 서버 본체는 프록시, TUI는 프록시를 채팅 서버로 알고 접속, 요청은 이벤트 서버로, 이벤트 서버는 apibond와 공유해도 됨,
채팅 이벤트는 별도 워커 서버가 처리)의 각 항목이다.

| 지시 | 시험 |
| --- | --- |
| 채팅서버 본체는 프록시 구현서버 / tui는 프록시를 채팅서버로 인식하고 접속 | 모든 `scenarios::` 시험이 `chat-proxy` 프로세스에 붙는다 |
| 프록시는 대부분의 요청을 이벤트서버로 전송 | 같은 시험. 프록시에는 디렉터리가 없어서, 방 명령의 답은 이벤트 서버를 거쳐 워커에서 온다 |
| 이벤트서버는 apibond의 이벤트서버를 공유해도 무방 | `topology::the_event_server_can_be_shared_with_apibond_types`: 같은 `ruvent-server`에 apibond 타입(1, 2, 3)으로 참여한 워커가 자기 이벤트 하나만 받고 채팅 명령은 하나도 받지 않음. 채팅은 그동안 정상. `chat-protocol` `events::tests::the_types_are_distinct_and_clear_of_apibond_…` |
| 채팅 이벤트를 처리하는 별도의 워커서버 | 모든 종단 시험이 `chat-worker`를 따로 띄운다. `topology::a_restarted_worker_ends_the_old_sessions_and_new_ones_work` |

워커를 분리하면서 생긴 동작의 시험:

| 동작 | 시험 |
| --- | --- |
| 프록시 여러 개가 방을 공유한다 | `topology::clients_of_two_proxies_share_rooms` |
| 죽은 프록시의 클라이언트는 워커가 뺀다 | `worker::directory::tests::a_proxy_that_stops_answering_…`, `a_proxy_is_given_misses_rounds_…`, `an_answer_to_a_round_not_pinged_yet_…`, `topology::a_dying_proxy_takes_its_clients_out_of_their_rooms`, `in_process::a_proxy_shutdown_says_bye_and_the_worker_then_removes_its_clients` |
| 워커가 재시작하면 옛 세션은 `bye{restarted}` | `topology::a_restarted_worker_ends_the_old_sessions_and_new_ones_work` |

요구사항 밖이지만 정한 동작의 시험:

| 동작 | 시험 |
| --- | --- |
| 소켓이 끊기면 핑을 기다리지 않고 바로 나간다 | `scenarios::a_dropped_connection_leaves_at_once` |
| 같은 uuid 재접속은 옛 연결을 끊는다 | `worker::directory::tests::a_second_hello_of_the_same_uuid_…`, `scenarios::the_same_uuid_connecting_again_…` |
| 잘못된 요청에는 오류로 답한다. 읽을 수 없는 프레임은 연결을 끊는다 | `scenarios::bad_requests_are_answered_and_bad_frames_end_the_connection`, `chat-protocol` 단위 시험 |
| 빠르게 보내는 클라이언트는 끊기지 않는다 | `scenarios::a_sender_flooding_the_room_stays_connected_and_every_member_gets_everything` |
| 프록시가 죽으면 그 연결이 모두 닫힌다 | `scenarios::a_killed_proxy_closes_every_connection` |
| 이벤트 서버 없이는 프록시가 기동하지 않는다 | `topology::without_its_event_server_the_proxy_refuses_to_start` |
| 두 번 처리된 명령 | `worker::directory::tests::running_create_or_join_twice_…` |
| 세션은 단계의 방·로비 변화를 답보다 먼저 받는다 | `worker::directory::tests::the_answer_is_the_last_event_of_every_step` |

## 측정 결과

[reports/measure-2026-11-27-split.txt](reports/measure-2026-11-27-split.txt)에서 옮겼다. release 빌드, 한 기계의 루프백, 참가자 20명이다.
클라이언트와 시계는 모두 시험 프로세스 안에 있다. 지연은 발신자가 `say`를 큐에 넣기 직전부터 참가자 연결이 `message` 프레임을 넘겨줄 때까지다.

| 항목 | 프로세스 안(워커·프록시·엔진 한 프로세스, SDK `Local`) | 세 프로세스(ruvent-server, chat-worker, chat-proxy) |
| --- | --- | --- |
| 메시지 팬아웃 지연 p50 / p99 / 최대(µs, 4000건) | 343 / 492 / 737 | 406 / 520 / 1559 |
| 2000개 연속 전송이 20명 모두에게 닿기까지(ms) | 28.9 | 24.6 |
| `join` 왕복 p50 / p99(µs, 100건) | 512 / 748 | 738 / 904 |
| `create` 왕복 p50 / p99(µs, 100건) | 423 / 596 | 641 / 804 |
| `leave` 왕복 p50 / p99(µs, 100건) | 406 / 672 | 561 / 761 |

방 명령은 프록시 → 이벤트 서버 → 워커 → 이벤트 서버 → 프록시를 돌아 세 프로세스에서 0.2 ms 남짓 더 걸린다. 메시지는 발송 하나라 차이가 작다.
연속 전송은 세 프로세스 쪽이 더 빨리 끝났다. 한 번씩만 잰 값이라 이 차이로 결론을 내리지 않는다.

## 측정에서 찾은 결함

첫 판(워커와 프록시가 한 프로세스)의 첫 측정에서 발신자 하나가 2000개를 연속으로 보내자 발신자가 `bye{slow}`로 끊겼다. 발신자 쪽 기록에는 `sent` 답
2000개가 모두 와 있었고 메아리 메시지는 중간에 끊겼다. 넘친 곳은 팬아웃 구성원 버퍼(`member_buffer`)라고 봤다. `sent` 답이 지나간 소켓 큐는 막히지 않았다.
세션 루프 하나가 들어오는 `say` 처리와 이벤트 전달을 함께 한다. 그런데 `select!`가 준비된 쪽을 무작위로 골라 전달이 밀렸다는 가설이다.

* 고친 것: 세션 루프를 `biased` 선택으로 바꿔 종료, 이벤트 전달(핑 포함), 클라이언트 프레임 순으로 본다. 이벤트를 다 넘긴 뒤에야 다음 프레임을 읽으므로 빠르게 보내는 클라이언트는 자기 소켓에서 기다린다.
* 처음 재현 시도는 가설을 확인하지 못했다. 고치기 전 코드(공정 선택)로 release 측정을 두 번 다시 돌렸는데 두 번 다 통과했다. 기본 버퍼 1024에서는 타이밍에 달린 경합이다.
* 첫 판의 확인: 회귀 시험의 `member_buffer`를 16으로 줄이자 공정 선택은 3회 모두 실패하고 `biased`는 3회 모두 통과했다.
* 프로세스 분리 뒤 다시 잰 값(각 5회): 버퍼 12에서 `biased` 5/5 통과, 공정 1/5 통과. 버퍼 8에서 `biased` 2/5, 공정 0/5. 버퍼 4에서는 둘 다 5회 모두 실패.
  회귀 시험은 12로 둔다. 버퍼 8에서 `biased`도 실패한 것은 팬아웃이 이벤트를 묶음으로 넘기기 때문으로 본다. 묶음 하나가 작은 버퍼를 한 번에 채운다(확인은 안 함).
  그래서 `biased`는 떼어질 위험을 낮출 뿐 막지는 못한다([constraints.md](constraints.md)).

## 확인하지 못한 것

* TUI를 실제 터미널에서 키로 조작하는 시험. 종단 시험은 TUI와 같은 연결 코드로 붙지만 화면과 키 처리는 `TestBackend` 단위 시험으로만 확인했다.
  손으로는 Windows 터미널에서 `chat`을 띄워 닉네임 화면과 접속 뒤 방 목록 화면이 그려지는 것까지 봤다(키 입력은 보내지 못했다).
* 실제 apibond 바이너리와 한 이벤트 서버를 함께 쓰는 시험. 공유 시험은 apibond 타입 번호로 참여한 SDK 워커로 대신했다.
* 이벤트 서버가 재시작되는 경우. 재접속은 ruvent SDK의 몫이고 그사이 메시지는 사라진다.
* 워커 둘을 띄운 경우(지원하지 않음, [constraints.md](constraints.md)).
* 여러 기계에 걸친 부하. 측정은 한 기계의 루프백이다.

## 실행 기록

| 파일 | 내용 |
| --- | --- |
| [reports/test-2026-11-27-split.txt](reports/test-2026-11-27-split.txt) | 프록시·워커 분리(커밋 `c26cd3d`): fmt·clippy 통과, 시험 82 통과·0 실패·2 무시(측정). 82 = chat-client 18 + chat-protocol 11 + chat-server 단위 35 + 종단 18 |
| [reports/measure-2026-11-27-split.txt](reports/measure-2026-11-27-split.txt) | 분리 뒤 측정(프로세스 안, 세 프로세스), 실행한 ruvent-server의 sha256, 세 프로세스 배치의 TUI 손 확인 로그 |
| [reports/test-2026-11-27-chat.txt](reports/test-2026-11-27-chat.txt) | 첫 판(한 프로세스 구성, 커밋 `d14992e`): fmt·clippy 통과, 시험 76 통과·0 실패·2 무시(측정) |
| [reports/measure-2026-11-27.txt](reports/measure-2026-11-27.txt) | 첫 판의 측정(내장 엔진, 원격 ruvent-server)과 TUI 손 확인 로그 |
