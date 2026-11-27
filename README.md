# chat

[ruvent](../ruvent) 위에 세운 TUI 채팅 서비스다. ruvent를 쓰는 두 번째 응용이고(첫째는 [apibondrust](../apibondrust)),
이벤트 서버가 채팅 같은 실시간 서비스에 맞는지 확인하는 용도도 겸한다.

```text
chat (TUI) ──TCP, 한 줄에 JSON 프레임 하나──► chat-server
                                              ├ 게이트웨이: 이 프로젝트의 ruvent 프록시. 접속, 프로토콜, 생존 확인 핑
                                              ├ 디렉터리 워커: 방과 참가자. 착수용 COMMAND를 하나씩 처리
                                              └ ruvent 엔진(기본: 같은 프로세스, 휘발) 또는 ruvent-server(설정)
```

* 서버는 클라이언트를 uuid로만 구분한다. 닉네임은 클라이언트가 정해 자기 프로필 파일에 둔다. 방에 들어가거나 말할 때 `card`라는
  불투명 문자열에 넣어 보낸다. 서버는 card를 읽지도 비교하지도 않는다. 닉네임이 겹쳐도 막지 않는다.
* 방을 열면 연 사람이 바로 그 방에 들어간다. 한 클라이언트는 한 번에 한 방에만 있다. 다른 방에 들어가면 앞 방에서 나온다.
* 방에 아무도 남지 않으면 그 단계에서 방을 지운다. 명시적 나가기, 접속 끊김, 생존 확인 핑 무응답, 같은 uuid의 재접속이 모두 해당한다.
* 생존 확인은 서버 전체에 하나뿐인 핑 주기로 돈다. 기본은 5초마다 한 번이다. 세 번 연속 응답하지 않은 클라이언트는 방에서 빠지고 연결이 끊긴다.

## 크레이트

| 크레이트 | 내용 |
| --- | --- |
| `chat-protocol` | 클라이언트 프레임(`Up`, `Down`), 줄 단위 인코딩과 길이 제한 리더, ruvent 이벤트 타입과 디렉터리 명령 payload |
| `chat-server` | 실행 파일 `chat-server`. 설정, 이벤트 백엔드(내장·원격), 디렉터리(순수 상태 기계 + 워커), 게이트웨이, 생존 확인 |
| `chat-client` | 실행 파일 `chat`(TUI). 프로필 저장, 전이중 연결, 클라이언트 상태 모델, 화면 |

## 빠른 실행

```sh
cargo build --release
target/release/chat-server                      # 127.0.0.1:7600, 내장 엔진
target/release/chat --server 127.0.0.1:7600     # 첫 실행에서 닉네임을 묻는다
```

## 문서

| 문서 | 내용 |
| --- | --- |
| [docs/architecture.md](docs/architecture.md) | 구성 선택과 이유, 크레이트·폴더, 채널과 이벤트, 흐름, 상태 선언, 타이머 |
| [docs/protocol.md](docs/protocol.md) | 클라이언트 프레임과 ruvent 이벤트 |
| [docs/usage.md](docs/usage.md) | 서버 설정과 실행, TUI 조작 |
| [docs/constraints.md](docs/constraints.md) | 정한 제약과 그 대가 |
| [docs/testing.md](docs/testing.md) | 시험 명령, 요구사항 ↔ 시험 지도, 측정, 실행 기록 |

## 검증

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

마지막 실행 기록은 [docs/reports/](docs/reports/)에 있다.
