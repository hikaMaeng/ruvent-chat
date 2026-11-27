# 구조

## 프로세스 배치

| 프로그램 | 수 | ruvent 쪽 역할 | 하는 일 |
| --- | --- | --- | --- |
| `chat-proxy` | 하나 이상 | 프록시 | TUI가 붙는 채팅 서버. TCP 접속, 줄 프로토콜, `hello`, 필드 검사, 소켓 큐, 클라이언트 `pong` 판정, 자기 `alive` |
| `ruvent-server` | 하나(또는 목록) | 이벤트 서버 | 착수용 명령을 워커에 배정하고 발송을 채널 구독자에게 넘긴다. apibond와 공유해도 된다 |
| `chat-worker` | 하나 | 워커 서버 | 방 디렉터리, 전역 생존 확인 핑의 라운드, 프록시 생존 판정 |

정한 이유는 다음과 같다.

* 일반 클라이언트는 이벤트 서버에 붙지 않는다(ruvent 원칙). TUI가 붙는 곳은 프록시다. TUI에게는 프록시가 곧 채팅 서버다.
* 프록시는 상태를 거의 갖지 않는다. 세션마다 현재 방과 대기 중인 요청 하나, 클라이언트 핑 기록만 둔다. 방과 참가자는 워커에 있으므로
  프록시를 여러 개 띄워도 방이 하나로 보인다.
* 방 목록과 참가자는 직렬로 바뀌어야 한다. 워커가 착수용 이벤트를 슬롯 1로 하나씩 처리하면 단일 작성자를 락 경합 없이 얻는다.
  세션마다 명령을 같은 채널에 넣으므로 ruvent의 대기 줄(채널, 타입)이 그 세션의 명령 순서를 지킨다.
* 이벤트 서버에는 채팅 정책이 없다. 방, 핑, 빈 방 제거, 프록시 생존 판정은 전부 워커와 프록시 코드다. ruvent는 고치지 않았다.
* 채팅 타입 번호는 1000번대다. apibond는 1–199번을 쓴다. 그래서 한 이벤트 서버를 함께 써도 서로의 이벤트를 배정받지 않는다.
  같은 서버를 쓸 때는 자격(토큰)만 따로 준다([usage.md](usage.md)).

워커가 다른 프로세스가 되면서 프록시가 죽는 경우를 다뤄야 한다. 죽은 프록시는 자기 클라이언트가 나갔다고 알려 주지 못한다.
그래서 전역 생존 확인 핑을 워커가 낸다. 프록시는 핑을 클라이언트에게 넘기면서 자기도 `alive`로 답한다. 클라이언트의 무응답은 소켓을 쥔
프록시가, 프록시의 무응답은 워커가 판정한다. 대가는 [constraints.md](constraints.md)에 있다.

## 크레이트와 폴더

```text
crates/chat-protocol/src/  frame/(Up, Down, 값 타입, tests.rs)  line/(인코딩, 길이 제한 리더, tests.rs)  events/(타입 번호, 로비 채널, Command, Tick)
crates/chat-server/src/    config/(ProxyConfig, WorkerConfig)  backend/(TCP 연결기)
                           proxy/(mod.rs 수락·alive, session.rs, view.rs, validate.rs, liveness.rs)
                           worker/(mod.rs 서비스·라운드 타이머, directory/ 순수 상태 기계와 tests.rs)
                           bin/(chat-proxy.rs, chat-worker.rs)
crates/chat-server/tests/  e2e/(support.rs, scenarios.rs, topology.rs, in_process.rs, measure.rs)
crates/chat-client/src/    profile/  net/  model/(mod.rs, tests.rs)  tui/(app/ 키와 효과, ui.rs 그리기)  main.rs
```

두 실행 파일을 한 패키지(`chat-server`)에 둔 것은 종단 시험 때문이다. 같은 패키지의 통합 시험만 `CARGO_BIN_EXE_*`로 실행 파일 경로를 받는다.
`worker/directory`, `proxy/view`, `proxy/liveness`, `model`, `tui/app`은 소켓과 시계가 없는 순수 코드다. 단위 시험이 이 코드를 직접 돌린다.

## 채널과 이벤트

| 채널 | 만드는 쪽 | 구독자 |
| --- | --- | --- |
| 로비 | 설정값(기본은 고정 UUIDv7 `LOBBY_CHANNEL`). 워커와 모든 프록시가 같은 값을 쓴다 | 모든 세션, 각 프록시의 alive 구성원 |
| 세션 | 프록시가 접속마다(`hello` 직후) | 그 세션 |
| 프록시 | 프록시 인스턴스 id(UUIDv7) | 없음. `alive` 명령을 등록하는 채널 |
| 방 | 프록시가 `create`마다. 방 id가 곧 채널 | 그 방에 있는 세션, 들어가려는 세션 |
| 워커 | 워커가 기동 때 | 없음. `TICK`을 등록하는 채널 |

| 타입 | 종류 | 채널 | 보내는 쪽 | 내용 |
| --- | --- | --- | --- | --- |
| `COMMAND` 1000 | 착수용 | 세션(클라이언트 명령), 프록시(`alive`) | 프록시 | `Command{proxy, client, req, op}` JSON |
| `TICK` 1001 | 착수용 | 워커 | 워커의 라운드 타이머 | `Tick{epoch}` JSON |
| `REPLY` 1010 | 발송 | 세션 | 워커(완료의 후속) | `welcome` · `reply` · `error` 프레임 한 줄 |
| `END` 1011 | 발송 | 옛 세션 | 워커 | `bye{superseded}` 한 줄 |
| `LOBBY` 1020 | 발송 | 로비 | 워커 | `lobby` 한 줄 |
| `PING` 1021 | 발송 | 로비 | 워커 | `ping{round, epoch}` 한 줄 |
| `PRESENCE` 1030 | 발송 | 방 | 워커 | `presence` 한 줄 |
| `MESSAGE` 1031 | 발송 | 방 | 프록시 | `message` 한 줄 |

발송 payload는 클라이언트에게 보낼 프레임 그대로다. 프록시는 엔벨롭의 payload를 소켓 큐에 넣기만 한다. 받는 사람마다 다시 인코딩하지 않는다.
프록시가 풀어 보는 것은 세션 채널의 `REPLY`(방 구독을 바꾸려고)와 `PING`(판정하려고)뿐이다.

## 흐름

**접속.** 프록시는 `hello{version, client}`를 `hello_timeout_ms` 안에 받는다. 세션 채널을 만들고 팬아웃 구성원 하나로 세션 채널과 로비를 구독한
뒤(효력까지 기다림) `COMMAND{Hello}`를 등록한다. 워커는 클라이언트를 이 세션과 프록시에 묶고 `welcome`(방 목록, 개정 번호, 생존 확인 규칙,
워커 epoch)을 보낸다. 세션은 welcome의 epoch와 `misses`를 기억한다.

**방 열기·들어가기.** 프록시는 대상 방을 먼저 구독하고(`create`면 방 id를 여기서 만든다) 명령을 등록한다. 답이 올 때까지 그 방의 이벤트는
버린다. 들어가기 전의 일이기 때문이다. 워커는 한 단계 안에서 이렇게 한다.

1. 다른 방에 있으면 그 방에서 뺀다(`presence left{moved}`, 비면 방 삭제와 `lobby remove`).
2. 새 방에 넣는다(`presence joined`, `lobby upsert`).
3. 마지막으로 세션에 `joined{room, members}`를 보낸다.

후속 발송은 완료와 한 단계에 같은 작업 연결로 등록된다. 그래서 세션은 방과 로비의 변화를 답보다 먼저 받는다. 로비 개정 번호도 순서대로 온다.
답을 받으면 프록시는 새 방을 현재 방으로 삼고 옛 방 구독을 푼다.

**말하기.** 프록시는 세션의 현재 방에 `MESSAGE`를 발송하고 `reply{sent}`로 답한다. 말한 사람도 그 방을 구독하므로 자기 메시지를 받는다.
다른 프록시의 세션도 같은 방 채널을 구독하므로 함께 받는다.

**나가기와 빈 방.** `leave`는 방에서 빼고 `left`로 답한다. 마지막 사람이 나가면 그 단계에서 방을 지우고 `lobby remove`를 낸다.

**끊김.** 소켓이 닫히거나(`bye` 포함) 프레임을 읽을 수 없거나 소켓 큐가 차면 세션이 끝난다. 프록시는 `COMMAND{Gone{reason}}`을 등록한다.
워커는 방에서 빼고 클라이언트 항목을 지운다. 답은 없다.

**전역 생존 확인.** 워커의 라운드 타이머가 `interval_ms`마다 자기 채널에 `TICK`을 등록한다. 틱은 명령과 같은 줄에서 하나씩 처리된다.

1. 워커는 라운드를 올린다. `misses` 라운드 연속 `alive`가 없는 프록시를 죽은 것으로 본다. 그 프록시의 클라이언트를 모두 방에서 뺀다(`ping_timeout`).
2. 로비에 `ping{round, epoch}`를 발송한다.
3. 각 프록시의 alive 구성원이 핑을 받아 `COMMAND{Alive{round}}`를 프록시 채널에 등록한다.
4. 각 세션도 같은 핑을 받는다. epoch가 welcome 때와 다르면 워커가 재시작한 것이므로 `bye{restarted}`로 끝낸다. 같으면 핑을 클라이언트에 넘기고
   미응답 수를 본다. `misses`개면 `bye{ping_timeout}`과 `Gone{ping_timeout}`으로 끝낸다.

`pong{round}`는 그 라운드와 그 앞의 핑을 모두 응답한 것으로 친다. 미응답은 실제로 넘긴 핑 수로 센다. 바쁜 세션이 라운드를 건너뛰어도 한 번 놓친 것은 한 번이다.

**같은 uuid 재접속.** 새 세션의 `Hello`가 오면(다른 프록시여도 된다) 워커는 옛 세션의 방에서 그 클라이언트를 빼고(`superseded`) 옛 세션 채널에
`END`를 보낸다. 옛 세션이 그 뒤에 보낸 명령은 `stale`이라 아무것도 바꾸지 않는다.

**프록시 종료와 사망.** 정상 종료(Ctrl-C)는 클라이언트에게 `bye{shutdown}`을 보내고 끝난다. 워커에게 따로 알리지 않는다. 비정상 종료와
마찬가지로 `alive`가 끊기면 워커가 `misses` 라운드 뒤에 그 프록시의 클라이언트를 뺀다.

**워커 재시작.** 새 워커는 epoch가 다르고 디렉터리가 비어 있다. 다음 핑에서 모든 프록시가 옛 세션을 `bye{restarted}`로 끝낸다. 클라이언트는 다시
접속하면 된다. 옛 워커가 남긴 `TICK`은 epoch가 달라 버린다.

## 상태 선언

| 상태 | 키 | 범위 | 수명 | 상한 | 정리 주체 |
| --- | --- | --- | --- | --- | --- |
| `Directory::rooms` | 방 uuid → 제목, 참가자(uuid → card) | 워커 인스턴스 | `create` ~ 마지막 참가자가 나가는 단계 | 참가자가 있는 방 수 ≤ 접속 수 | `leave_room` |
| `Directory::clients` | 클라이언트 uuid → 세션 채널, 프록시, 방 | 워커 인스턴스 | `Hello` ~ `Gone`, 같은 uuid의 다음 `Hello`, 프록시 사망 | 접속 수 | 프록시가 보내는 `Gone`, `tick` |
| `Directory::proxies` | 프록시 id → 마지막으로 답한 라운드 | 워커 인스턴스 | 첫 명령 ~ `misses` 라운드 무응답 | 살아 있는 프록시 + 죽어 가는 프록시 | `tick` |
| `Directory::rev`, `round` | 없음 | 워커 인스턴스 | 프로세스 | u64 | 없음. 로비 변화마다, 틱마다 1씩 오름 |
| `View`(세션별) | 현재 방, 대기 중인 `create`/`join` 하나 | 세션 | 접속 ~ 끊김 | 방 하나 + 대기 하나 | 워커 답 |
| `Watch`(세션별) | 넘겼으나 응답 없는 핑 라운드 | 세션 | welcome ~ 끊김 | `misses` | `pong` |
| 소켓 큐 | 보낼 프레임 줄 | 세션 | 접속 ~ 끊김 | `client_queue` | 쓰기 태스크. 가득 차면 연결을 끊음(`slow`) |
| 팬아웃 구성원 버퍼 | 받은 엔벨롭 | 세션 | 접속 ~ 끊김 | `member_buffer` | ruvent-proxy. 가득 차면 구성원을 떼고 세션이 끝남 |
| 클라이언트 `State::log` | 현재 방의 줄 | TUI | 방에 있는 동안 | `HISTORY` 500줄 | 다른 방에 들어갈 때, 오래된 줄부터 |

## 타이머

* 워커의 라운드 타이머 하나. 요구사항 자체가 주기적인 전역 핑이라 둔다. 폴링 루프가 아니다. 디렉터리를 직접 건드리지 않고 `TICK`을 등록할 뿐이다.
* 프록시에는 주기 타이머가 없다. 핑 판정은 워커의 핑이 도착할 때 한다.
* 기한: `hello_timeout_ms`(첫 프레임), `close_ms`(닫는 연결의 마지막 쓰기), `startup_timeout_ms`(프록시가 이벤트 서버를 기다림), `shutdown_grace_ms`(종료 때 세션 정리).
* 그 밖에는 시계를 기다리지 않는다. 워커 답, 방 이벤트, 소켓 입력은 모두 통지로 깨어난다.
