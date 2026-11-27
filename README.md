# chat

[ruvent](../ruvent) 위에 세운 TUI 채팅 서비스다. ruvent를 쓰는 두 번째 응용이고(첫째는 [apibondrust](../apibondrust)),
이벤트 서버가 채팅 같은 실시간 서비스에 맞는지 확인하는 용도도 겸한다.

```text
chat (TUI) ──TCP, 한 줄에 JSON 프레임 하나──► chat-proxy   TUI가 "채팅 서버"로 아는 프로그램. ruvent 프록시
                                               │  방 명령(착수용), 메시지(발송), alive
                                               ▼
                                         ruvent-server     apibond와 함께 써도 된다(타입 번호가 겹치지 않음)
                                               │  명령·틱 배정        ▲ 답·로비·핑·참가 알림(발송)
                                               ▼                     │
                                         chat-worker ───────────────┘  방 디렉터리와 전역 생존 확인 핑. ruvent 워커 서버
```

* 채팅 서버 본체는 프록시(`chat-proxy`)다. 접속, 프로토콜, 필드 검사, 클라이언트 핑 응답 판정만 하고 나머지 요청은 이벤트 서버로 보낸다.
  프록시는 여러 개를 띄워도 된다. 방은 프록시를 가리지 않고 공유된다.
* 채팅 이벤트는 별도 워커 서버(`chat-worker`)가 처리한다. 방과 참가자 목록이 워커에 있다. 전역 생존 확인 핑의 라운드도 워커가 정한다.
* 서버는 클라이언트를 uuid로만 구분한다. 닉네임은 클라이언트가 정해 자기 프로필 파일에 둔다. 방에 들어가거나 말할 때 `card`라는
  불투명 문자열에 넣어 보낸다. 서버는 card를 읽지도 비교하지도 않는다. 닉네임이 겹쳐도 막지 않는다.
* 방을 열면 연 사람이 바로 그 방에 들어간다. 한 클라이언트는 한 번에 한 방에만 있다. 다른 방에 들어가면 앞 방에서 나온다.
* 방에 아무도 남지 않으면 그 단계에서 방을 지운다. 명시적 나가기, 접속 끊김, 핑 무응답, 같은 uuid의 재접속, 프록시 사망이 모두 해당한다.
* 생존 확인 핑은 서비스 전체에 하나다. 워커가 5초마다 라운드를 올려 모든 프록시를 거쳐 모든 클라이언트에 보낸다. 세 번 연속 응답하지 않은
  클라이언트는 방에서 빠지고 연결이 끊긴다. 같은 핑에 응답하지 않는 프록시는 워커가 죽은 것으로 본다. 그 프록시의 클라이언트는 모두 빠진다.

## 크레이트

| 크레이트 | 내용 |
| --- | --- |
| `chat-protocol` | 클라이언트 프레임(`Up`, `Down`), 줄 단위 인코딩과 길이 제한 리더, ruvent 이벤트 타입·로비 채널·명령 payload |
| `chat-server` | 실행 파일 `chat-proxy`, `chat-worker`. 설정, 이벤트 서버 연결, `proxy/`(세션, 방 구독, 핑 판정, alive), `worker/`(디렉터리, 라운드 타이머) |
| `chat-client` | 실행 파일 `chat`(TUI). 프로필 저장, 전이중 연결, 클라이언트 상태 모델, 화면 |

## 빠른 실행

```sh
cargo build --release
# ruvent 저장소에서(apibond가 쓰는 서버가 있으면 그것을 써도 된다)
cargo run --release -p ruvent-server -- ../chat/deploy/ruvent-server.example.json
# chat 저장소에서
CHAT_EVENTS_TOKEN=chat-secret-change-me target/release/chat-worker --config deploy/chat-worker.example.json
CHAT_EVENTS_TOKEN=chat-secret-change-me target/release/chat-proxy  --config deploy/chat-proxy.example.json
target/release/chat --server 127.0.0.1:7600     # 첫 실행에서 닉네임을 묻는다
```

## 문서

| 문서 | 내용 |
| --- | --- |
| [docs/architecture.md](docs/architecture.md) | 프로세스 배치와 이유, 크레이트·폴더, 채널과 이벤트, 흐름, 상태 선언, 타이머 |
| [docs/protocol.md](docs/protocol.md) | 클라이언트 프레임과 ruvent 이벤트 |
| [docs/usage.md](docs/usage.md) | 세 프로그램의 설정과 실행, apibond와 이벤트 서버 공유, TUI 조작 |
| [docs/constraints.md](docs/constraints.md) | 정한 제약과 그 대가 |
| [docs/testing.md](docs/testing.md) | 시험 명령, 요구사항 ↔ 시험 지도, 측정, 실행 기록 |

## 검증

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

마지막 실행 기록은 [docs/reports/](docs/reports/)에 있다.
