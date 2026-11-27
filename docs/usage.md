# 사용법

세 프로그램을 띄운다. 순서는 상관없다. 프록시는 이벤트 서버가 준비될 때까지 기다리고(`startup_timeout_ms`), 워커와 프록시는 끊기면 ruvent SDK가 다시 붙는다.

1. `ruvent-server`: 이벤트 서버. apibond가 이미 쓰는 서버를 함께 써도 된다.
2. `chat-worker`: 하나.
3. `chat-proxy`: 하나 이상. TUI는 이 주소로 붙는다.

## 이벤트 서버

```sh
# ruvent 저장소에서
cargo run --release -p ruvent-server -- ../chat/deploy/ruvent-server.example.json
```

[deploy/ruvent-server.example.json](../deploy/ruvent-server.example.json)은 저널이 없는 휘발 서버다. 자격 하나에 채팅이 쓰는 메서드
(`register_claimable`, `register_dispatch`, `claim`, `complete`, `delete`, `subscribe`, `unsubscribe`)를 준다.
채팅 상태는 워커 메모리에만 있으므로 저널이 없어도 잃는 것이 없다.

### apibond와 같은 이벤트 서버 쓰기

apibond의 ruvent 설정에 채팅용 자격을 하나 더하면 된다. 예: [deploy/ruvent-server.shared-with-apibond.example.json](../deploy/ruvent-server.shared-with-apibond.example.json).
apibond의 타입은 1–199번, 채팅의 타입은 1000번대다. 그래서 서로의 이벤트를 배정받지 않는다. 그 서버에 저널이 있으면 채팅의 착수용 이벤트(방 명령, `alive`, `TICK`)도 저널에 쓴다.

## 채팅 워커

```sh
chat-worker [--config <file.json>]
```

시작하면 표준 출력에 `WORKING <epoch>` 한 줄을 낸다. 로그는 표준 오류로 간다(`RUST_LOG`, 기본 `info`). Ctrl-C로 멈춘다.

| 키 | 기본값 | 뜻 |
| --- | --- | --- |
| `events.servers` | `["127.0.0.1:7400"]` | ruvent-server 주소 목록 |
| `events.token_env` | `CHAT_EVENTS_TOKEN` | ruvent 토큰을 읽을 환경 변수 이름 |
| `lobby` | `01900000-0000-7000-8000-00000000c4a7` | 로비 채널(UUIDv7). 모든 프록시와 같은 값 |
| `liveness.interval_ms` | 5000 | 전역 생존 확인 핑 주기 |
| `liveness.misses` | 3 | 연속으로 놓쳐도 되는 핑 수. 클라이언트는 그 프록시가, 프록시는 워커가 센다. 다음 라운드에 뺀다 |

생존 확인 기본값(5초, 3회)이면 응답을 멈춘 클라이언트나 죽은 프록시의 클라이언트는 15~20초 뒤에 빠진다. 이 값은 제품 정책으로 정했다. 측정으로 고른 값은 아니다.
SDK의 TCP keepalive(약 30초)보다 빨리 알아채도록 골랐다. 클라이언트는 `welcome`에서 이 값을 받는다.

## 채팅 프록시

```sh
chat-proxy [--config <file.json>] [--listen <addr>]
```

클라이언트를 받을 준비가 되면 표준 출력에 `LISTENING <주소>` 한 줄을 낸다. `--listen 127.0.0.1:0`이면 빈 포트를 고른다.
Ctrl-C를 받으면 모든 클라이언트에 `bye{shutdown}`을 보내고 멈춘다. 그 프록시의 클라이언트는 워커가 `alive`가 끊긴 것을 보고 뺀다.

| 키 | 기본값 | 뜻 |
| --- | --- | --- |
| `listen` | `127.0.0.1:7600` | 클라이언트를 받는 주소 |
| `events.servers`, `events.token_env` | 워커와 같음 | 이벤트 서버 |
| `lobby` | 워커와 같음 | 로비 채널 |
| `limits.frame_bytes` | 65536 | 클라이언트 프레임 한 줄 최대 바이트 |
| `limits.title_chars` | 64 | 방 제목 최대 글자 수 |
| `limits.card_bytes` | 256 | card 최대 바이트 |
| `limits.text_bytes` | 4096 | 메시지 최대 바이트 |
| `limits.hello_timeout_ms` | 5000 | 접속 뒤 `hello`까지 기다리는 시간 |
| `limits.client_queue` | 1024 | 한 클라이언트 소켓에 쌓아 두는 프레임 수. 넘으면 `bye{slow}` |
| `limits.member_buffer` | 1024 | ruvent-proxy 팬아웃이 세션 하나에 쌓아 두는 이벤트 수 |
| `limits.close_ms` | 2000 | 닫는 연결이 마지막 프레임을 쓰는 데 주는 시간 |
| `startup_timeout_ms` | 10000 | 이벤트 서버가 준비되기를 기다리는 시간. 넘으면 기동 실패 |
| `shutdown_grace_ms` | 5000 | 종료 때 세션 정리를 기다리는 시간 |

두 프로그램 모두 설정 파일은 JSON 하나이고 모든 키가 선택이다. 고칠 값만 적는다. 모르는 키는 거부한다.
예: [deploy/chat-worker.example.json](../deploy/chat-worker.example.json), [deploy/chat-proxy.example.json](../deploy/chat-proxy.example.json).

## TUI 클라이언트

```sh
chat [--server <addr>] [--profile <file>]
```

첫 실행에서는 닉네임을 묻는다. 입력하면 새 uuid(v4)와 함께 프로필 파일에 저장하고 접속한다. 다음 실행부터는 묻지 않고 그 uuid로 접속한다.
프로필 기본 위치는 `<설정 폴더>/ruvent-chat/profile.json`이다(Windows: `%APPDATA%\ruvent-chat\profile.json`). 닉네임을 바꾸려면 파일을 고친다.
uuid를 바꾸면 서버에게는 다른 클라이언트다.

| 화면 | 키 |
| --- | --- |
| 닉네임 | 글자 입력, Enter 저장하고 접속, Esc 종료 |
| 방 목록 | ↑↓(또는 k j) 선택, Enter 참가, `n` 새 방(제목 입력 뒤 Enter), `r` 새로고침, `q`·Esc 종료 |
| 방 | 글자 입력, Enter 보내기, `/leave` 또는 Esc 나가기, `/quit` 종료 |
| 연결 종료 | 이유를 보여 준다. q·Esc·Enter 종료 |

Ctrl-C는 어느 화면에서나 종료다. 접속 중이면 `bye`를 보내고 닫는다. 연결이 끊기면 다시 붙지 않는다. 클라이언트를 다시 띄운다.
