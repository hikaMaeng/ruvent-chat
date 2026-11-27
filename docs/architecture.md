# 구조

## 구성 선택

채팅 서버는 프로세스 하나다. 그 안에 게이트웨이, 디렉터리 워커, ruvent 연결이 있다. ruvent 이벤트 서버는 설정으로 고른다.

| `events.mode` | 이벤트 서버 | 쓰는 경우 |
| --- | --- | --- |
| `embedded`(기본) | 같은 프로세스의 `Engine::volatile`, SDK `link::Local`로 연결 | 요구사항의 "단일 채팅 서버". 운영할 프로세스가 하나이고 네트워크 홉이 없다 |
| `remote` | `ruvent-server` 프로세스(들), SDK `link::Tcp`로 연결 | 이벤트 서버를 따로 운영하거나 같은 이벤트 서버에서 다른 워커를 함께 돌릴 때 |

정한 이유는 다음과 같다.

* 일반 클라이언트는 이벤트 서버에 붙지 않는다(ruvent 원칙). TUI가 붙는 곳은 이 프로젝트의 프록시, 곧 게이트웨이다.
  클라이언트 프로토콜, 핑, 역압, 필드 검사는 모두 게이트웨이에 있다.
* 방 목록과 참가자는 직렬로 바뀌어야 하는 상태다. 이것을 착수용 이벤트를 하나씩 처리하는 워커(슬롯 1)에 두면 단일 작성자를
  락 없이 얻는다. 세션마다 명령을 같은 채널에 넣으므로 ruvent의 대기 줄(채널, 타입)이 그 세션의 명령 순서를 지킨다.
* 이벤트 서버에는 채팅 정책이 하나도 없다. 방, 핑, 빈 방 제거는 전부 워커와 게이트웨이 코드다. ruvent는 고치지 않았다.
* 내장과 원격은 SDK 연결기만 다르다. 생산자, 워커, 팬아웃 코드는 같다. 종단 시험이 두 모드를 모두 돌린다.
* 엔진은 휘발이다. 디렉터리가 채팅 서버 메모리에 있으므로, 저널이 미처리 명령을 되살려도 답할 상태가 없다. 같은 이유로 원격 예시 설정도 저널을 끈다.

대가는 [constraints.md](constraints.md)에 있다.

## 크레이트와 폴더

```text
crates/chat-protocol/src/  frame/(Up, Down, 값 타입, tests.rs)  line/(인코딩, 길이 제한 리더, tests.rs)  events/(타입 번호, Command)
crates/chat-server/src/    config/  backend/  directory/(mod.rs 순수 상태 기계, worker.rs, tests.rs)  gateway/(mod.rs 수락, session.rs, view.rs, validate.rs)  liveness/  main.rs
crates/chat-server/tests/  e2e/(support.rs, scenarios.rs, remote.rs, in_process.rs, measure.rs)
crates/chat-client/src/    profile/  net/  model/(mod.rs, tests.rs)  tui/(app/ 키와 효과, ui.rs 그리기)  main.rs
```

`directory`, `gateway/view`, `liveness`의 판정, `model`, `tui/app`은 소켓과 시계가 없는 순수 코드다. 단위 시험은 이 부분을 직접 돌린다.

## 채널과 이벤트

채널은 모두 UUIDv7이고 게이트웨이가 만든다.

| 채널 | 만드는 때 | 구독자 |
| --- | --- | --- |
| 로비 | 서버 기동 때 하나 | 모든 세션 |
| 세션 | 접속마다 하나(`hello` 직후) | 그 세션 |
| 방 | `create`마다 하나. 방 id가 곧 채널 | 그 방에 있는 세션, 들어가려는 세션 |

| 타입 | 종류 | 채널 | 보내는 쪽 | 내용 |
| --- | --- | --- | --- | --- |
| `COMMAND` 10 | 착수용 | 세션 | 게이트웨이 | `Command{instance, client, req, op}` JSON |
| `REPLY` 110 | 발송 | 세션 | 디렉터리(완료의 후속) | `welcome` · `reply` · `error` 프레임 한 줄 |
| `END` 111 | 발송 | 옛 세션 | 디렉터리 | `bye{superseded}` 한 줄 |
| `LOBBY` 120 | 발송 | 로비 | 디렉터리 | `lobby` 한 줄 |
| `PRESENCE` 130 | 발송 | 방 | 디렉터리 | `presence` 한 줄 |
| `MESSAGE` 131 | 발송 | 방 | 게이트웨이 | `message` 한 줄 |

발송 payload는 클라이언트에게 보낼 프레임 그대로다. 게이트웨이는 받은 엔벨롭의 payload를 소켓 큐에 넣기만 하고, 받는 사람마다 다시 인코딩하지 않는다.
세션 채널의 `REPLY`만 게이트웨이가 풀어 본다. 방 구독을 바꿔야 하기 때문이다.

## 흐름

**접속.** 게이트웨이는 `hello{version, client}`를 `hello_timeout_ms` 안에 받는다. 세션 채널을 만들고 팬아웃 구성원 하나로 세션 채널과 로비를 구독한
뒤(효력까지 기다림) `COMMAND{Hello}`를 등록한다. 디렉터리는 클라이언트를 이 세션에 묶고 `welcome`(방 목록, 개정 번호, 생존 확인 규칙)을 보낸다.

**방 열기·들어가기.** 게이트웨이는 대상 방을 먼저 구독하고(`create`면 방 id를 여기서 만든다) 명령을 등록한다. 답이 올 때까지 그 방의 이벤트는
버린다. 들어가기 전의 일이기 때문이다. 디렉터리는 한 단계 안에서 이렇게 한다.

1. 다른 방에 있으면 그 방에서 뺀다(`presence left{moved}`, 비면 방 삭제와 `lobby remove`).
2. 새 방에 넣는다(`presence joined`, `lobby upsert`).
3. 마지막으로 세션에 `joined{room, members}`를 보낸다.

후속 발송은 완료와 한 단계에 등록되므로, 세션은 방과 로비의 변화를 답보다 먼저 받는다. 답을 받으면 게이트웨이는 새 방을 현재 방으로 삼고 옛 방 구독을 푼다.

**말하기.** 게이트웨이는 세션의 현재 방에 `MESSAGE`를 발송하고 `reply{sent}`로 답한다. 말한 사람도 그 방을 구독하므로 자기 메시지를 받는다.

**나가기와 빈 방.** `leave`는 방에서 빼고 `left`로 답한다. 마지막 사람이 나가면 그 단계에서 방을 지우고 `lobby remove`를 낸다.

**끊김.** 소켓이 닫히거나(`bye` 포함) 프레임을 읽을 수 없거나 소켓 큐가 차면 세션이 끝나고, 게이트웨이가 `COMMAND{Gone{reason}}`을 등록한다.
디렉터리는 방에서 빼고 클라이언트 항목을 지운다. 답은 없다.

**생존 확인.** [liveness](../crates/chat-server/src/liveness/mod.rs)의 전역 타이머가 `interval_ms`마다 라운드 번호를 올린다. 각 세션은 새 라운드를 보면
그 클라이언트의 미응답 핑 수를 본다. `misses`개면 `bye{ping_timeout}`을 보내고 `Gone{ping_timeout}`으로 끝낸다. 아니면 `ping{round}`를 보낸다.
`pong{round}`는 그 라운드와 그 앞의 핑을 모두 응답한 것으로 친다. 미응답은 실제로 보낸 핑 수로 센다. 바쁜 세션이 라운드를 건너뛰어도 한 번 놓친 것은 한 번이다.

**같은 uuid 재접속.** 새 세션의 `Hello`가 오면 디렉터리는 옛 세션의 방에서 그 클라이언트를 빼고(`superseded`) 옛 세션 채널에 `END`를 보낸다.
옛 세션이 그 뒤에 보낸 명령은 `stale`이라 아무것도 바꾸지 않는다.

## 상태 선언

| 상태 | 키 | 범위 | 수명 | 상한 | 정리 주체 |
| --- | --- | --- | --- | --- | --- |
| `Directory::rooms` | 방 uuid → 제목, 참가자(uuid → card) | 서버 인스턴스 | `create` ~ 마지막 참가자가 나가는 단계 | 참가자가 있는 방 수 ≤ 접속 수 | `leave_room` |
| `Directory::clients` | 클라이언트 uuid → 세션 채널, 방 | 서버 인스턴스 | `Hello` ~ `Gone` 또는 같은 uuid의 다음 `Hello` | 접속 수 | 세션이 어떤 이유로 끝나든 게이트웨이가 보내는 `Gone` |
| `Directory::rev` | 없음 | 서버 인스턴스 | 프로세스 | u64 | 없음. 로비 변화마다 1씩 오름 |
| `View`(세션별) | 현재 방, 대기 중인 `create`/`join` 하나 | 세션 | 접속 ~ 끊김 | 방 하나 + 대기 하나 | 디렉터리 답 |
| `Watch`(세션별) | 응답 안 된 핑 라운드 | 세션 | 접속 ~ 끊김 | `misses` | `pong` |
| 소켓 큐 | 보낼 프레임 줄 | 세션 | 접속 ~ 끊김 | `client_queue` | 쓰기 태스크. 가득 차면 연결을 끊음(`slow`) |
| 팬아웃 구성원 버퍼 | 받은 엔벨롭 | 세션 | 접속 ~ 끊김 | `member_buffer` | ruvent-proxy. 가득 차면 구성원을 떼고 세션이 끝남 |
| 클라이언트 `State::log` | 현재 방의 줄 | TUI | 방에 있는 동안 | `HISTORY` 500줄 | 다른 방에 들어갈 때, 오래된 줄부터 |

## 타이머

* 생존 확인 전역 타이머 하나. 요구사항 자체가 주기적 핑이라 둔다. 폴링 루프가 아니다.
* 기한: `hello_timeout_ms`(첫 프레임), `close_ms`(닫는 연결의 마지막 쓰기), `startup_timeout_ms`(원격 이벤트 서버 준비), `shutdown_grace_ms`(종료 때 세션 정리).
* 그 밖에는 시계를 기다리지 않는다. 디렉터리 답, 방 이벤트, 소켓 입력은 모두 통지로 깨어난다.
