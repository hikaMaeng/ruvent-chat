# ruvent-chat

터미널(TUI)에서 쓰는 채팅 서비스다. 이벤트 서버 라이브러리 [ruvent](https://github.com/hikaMaeng/ruvent) 위에 세웠고,
[apibondrust](https://github.com/hikaMaeng/apibondrust)에 이은 ruvent의 두 번째 응용이다. 이벤트 서버가 채팅 같은 실시간
서비스에 맞는지 확인하는 용도도 겸한다.

```text
chat (TUI) ──TCP, 한 줄에 JSON 프레임 하나──► chat-proxy   TUI가 "채팅 서버"로 아는 프로그램. ruvent 프록시
                                               │  방 명령(착수용), 메시지(발송), alive
                                               ▼
                                         ruvent-server     apibond와 함께 써도 된다(타입 번호가 겹치지 않음)
                                               │  명령 · 틱 배정        ▲ 답 · 로비 · 핑 · 참가 알림(발송)
                                               ▼                       │
                                         chat-worker ─────────────────┘  방 목록과 전역 생존 확인 핑. ruvent 워커 서버
```

## 동작

채팅 서버에 처음 붙을 때 닉네임을 정한다. 닉네임은 클라이언트의 프로필 파일에 저장된다. 클라이언트는 고유 uuid로 식별된다.
서버는 uuid로만 구분한다. 닉네임은 방에 들어가거나 말할 때 `card`라는 문자열에 넣어 보낸다. 서버는 이 값을 읽지도 비교하지도
않는다. 그래서 닉네임이 겹쳐도 막지 않는다.

접속하면 방 목록이 보인다. 방을 열거나 들어가거나 나갈 수 있다. 방을 연 사람은 바로 그 방에 들어간다. 한 클라이언트는 한 번에
한 방에만 있다. 다른 방에 들어가면 앞 방에서 나온다. 방에 아무도 남지 않으면 그 자리에서 방을 지운다. 명시적으로 나간 경우, 접속이
끊긴 경우, 생존 확인 핑에 응답하지 않은 경우, 같은 uuid로 다시 접속한 경우, 프록시가 죽은 경우가 모두 해당한다.

생존 확인 핑은 서비스 전체에 하나다. 워커가 5초마다 라운드를 올리면 모든 프록시를 거쳐 모든 클라이언트에 전달된다. 세 번 연속
응답하지 않은 클라이언트는 방에서 빠지고 연결이 끊긴다. 같은 핑에 응답하지 않는 프록시는 워커가 죽은 것으로 보고, 그 프록시의
클라이언트를 모두 뺀다. 주기와 허용 횟수는 `chat-worker` 설정의 기본값이다.

| 프로그램 | 하는 일 |
| --- | --- |
| `chat-proxy` | 채팅 서버. 접속, 프로토콜, 필드 검사, 클라이언트 핑 응답 판정만 하고 나머지는 이벤트 서버로 보낸다. 여러 대 띄워도 방은 공유된다 |
| `chat-worker` | 방과 참가자 목록을 관리하고 핑 라운드를 정하는 워커 서버 |
| `chat` | TUI 클라이언트. 소켓 하나로 보내고 받기를 동시에 처리 |

## 받아서 빌드하기

ruvent를 `../ruvent` 상대 경로로 참조하므로 두 저장소를 같은 폴더 아래에 나란히 받는다. Rust 1.89 이상이 필요하다.

```sh
git clone https://github.com/hikaMaeng/ruvent
git clone https://github.com/hikaMaeng/ruvent-chat
cd ruvent-chat
cargo build --release
```

## 실행

```sh
# 이벤트 서버(ruvent 저장소에서). apibond가 쓰는 서버가 있으면 그것을 같이 써도 된다
cargo run --release -p ruvent-server -- ../ruvent-chat/deploy/ruvent-server.example.json
# 워커와 채팅 서버(ruvent-chat 저장소에서)
CHAT_EVENTS_TOKEN=chat-secret-change-me target/release/chat-worker --config deploy/chat-worker.example.json
CHAT_EVENTS_TOKEN=chat-secret-change-me target/release/chat-proxy  --config deploy/chat-proxy.example.json
# 클라이언트. 첫 실행에서 닉네임을 묻는다
target/release/chat --server 127.0.0.1:7600
```

TUI 조작과 설정 항목은 [docs/usage.md](docs/usage.md)에 있다.

## 크레이트

| 크레이트 | 내용 |
| --- | --- |
| `chat-protocol` | 클라이언트 프레임(`Up`, `Down`), 줄 단위 인코딩과 길이 제한 리더, ruvent 이벤트 타입 · 로비 채널 · 명령 payload |
| `chat-server` | 실행 파일 `chat-proxy`, `chat-worker`. 설정, 이벤트 서버 연결, `proxy/`(세션, 방 구독, 핑 판정, alive), `worker/`(방 목록, 라운드 타이머) |
| `chat-client` | 실행 파일 `chat`(TUI). 프로필 저장, 전이중 연결, 클라이언트 상태, 화면 |

## 검증

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

종단 시험은 실제 `ruvent-server`, `chat-worker`, `chat-proxy`를 띄우고 시험용 클라이언트 여러 개로 요구사항을 한 줄씩 확인한다.
`ruvent-server`는 옆의 ruvent 저장소에서 한 번 빌드해 쓴다(`RUVENT_SERVER_BIN`으로 바꿀 수 있다).

| 무엇 | 결과 | 기록 |
| --- | --- | --- |
| 전체 시험 | 82개 통과, 0개 실패(측정 2개는 기본 실행에서 제외) | `docs/reports/test-2026-11-27-split.txt` |
| 측정: 세 프로그램을 따로 띄우고 참가자 20명 | 메시지가 모든 참가자에게 닿는 지연 p50 406 µs, p99 520 µs | `docs/reports/measure-2026-11-27-split.txt` |

TUI를 실제 터미널에서 키로 조작하는 자동 시험은 없다. 화면 아래의 상태 모델과 연결 계층만 시험한다.

## 문서

| 문서 | 내용 |
| --- | --- |
| [docs/architecture.md](docs/architecture.md) | 프로세스 배치와 이유, 크레이트와 폴더, 채널과 이벤트, 흐름, 상태, 타이머 |
| [docs/protocol.md](docs/protocol.md) | 클라이언트 프레임과 ruvent 이벤트 |
| [docs/usage.md](docs/usage.md) | 세 프로그램의 설정과 실행, apibond와 이벤트 서버 공유, TUI 조작 |
| [docs/constraints.md](docs/constraints.md) | 정한 제약과 그 대가 |
| [docs/testing.md](docs/testing.md) | 시험 명령, 요구사항 ↔ 시험 지도, 측정, 실행 기록 |
