# 프로토콜

## 클라이언트 ↔ 채팅 서버(`chat-proxy`)

TCP 위에 한 줄에 JSON 객체 하나다. 줄 끝은 `\n`(앞의 `\r`은 버린다). JSON이 문자열 안의 줄바꿈을 이스케이프하므로 한 줄이 곧 프레임 하나다.
모든 프레임에 `t` 태그가 있다. 정의는 [chat-protocol/src/frame](../crates/chat-protocol/src/frame/mod.rs), 버전은 `PROTOCOL_VERSION` = 1이다.

### 클라이언트 → 서버 (`Up`)

| `t` | 필드 | 답 |
| --- | --- | --- |
| `hello` | `version`, `client`(uuid) | `welcome`. 첫 프레임이어야 하고, 아니면 `bye{protocol}` |
| `list` | `req` | `reply{rooms}` |
| `create` | `req`, `title`, `card` | `reply{joined}`. 연 사람이 바로 들어간 상태 |
| `join` | `req`, `room`, `card` | `reply{joined}`. 다른 방에 있었으면 먼저 그 방에서 나온다 |
| `leave` | `req` | `reply{left}` |
| `say` | `req`, `text`, `card` | `reply{sent}`. 메시지는 방의 모두(자신 포함)에게 `message`로 간다 |
| `pong` | `round` | 없음 |
| `bye` | 없음 | 없음. 서버는 연결을 닫고 방에서 뺀다 |

`req`는 클라이언트가 고르는 번호이고 답에 그대로 돌아온다. 실패하면 `error{req, code, message}`가 온다.

| `code` | 뜻 |
| --- | --- |
| `no_such_room` | 그 방이 없다 |
| `not_in_room` | 방에 없는데 `leave`·`say`를 보냈다 |
| `bad_request` | 제목이 비었거나 길다, card·text가 길다, 방 id가 UUIDv7이 아니다, 앞의 `create`/`join` 답을 아직 못 받았다 |
| `stale` | 같은 uuid의 다른 연결이 이미 이 클라이언트를 가져갔다 |

### 서버 → 클라이언트 (`Down`)

| `t` | 필드 | 언제 |
| --- | --- | --- |
| `welcome` | `client`, `epoch`, `rev`, `rooms`, `liveness{interval_ms, misses}` | `hello`의 답. `epoch`는 디렉터리를 가진 워커 인스턴스 |
| `reply` | `req`, `body` | 요청의 답. `body.kind`: `rooms{rev, rooms}` · `joined{room, members}` · `left{room}` · `sent` |
| `error` | `req`, `code`, `message` | 요청 실패 |
| `lobby` | `rev`, `change` | 방 목록 변화. `change.op`: `upsert{room}` · `remove{room}` |
| `presence` | `room`, `client`, `card`, `kind` | 방에 누가 들어옴(`joined`) 또는 나감(`left{reason}`) |
| `message` | `room`, `from`, `card`, `text` | 방의 메시지 |
| `ping` | `round`, `epoch` | 전역 생존 확인. 워커가 내고 프록시가 넘긴다. 같은 `round`로 `pong`을 보낸다 |
| `bye` | `reason` | 서버가 연결을 닫는다: `ping_timeout` · `superseded` · `slow` · `protocol` · `shutdown` · `restarted` |

`leave_reason`은 `left`(명시적 나가기), `moved`(다른 방으로), `disconnected`(연결 끊김), `ping_timeout`(클라이언트나 그 프록시가 핑에 응답하지 않음),
`superseded`(같은 uuid 재접속) 다섯이다. `bye{restarted}`는 채팅 워커가 다시 뜬 경우에 온다. 그 연결이 있던 방은 이미 없다.

### 규칙

* 방 목록은 개정 번호 `rev`로 맞춘다. `welcome`과 `rooms` 답은 그 개정의 전체 목록이고, `lobby` 변화는 `rev`가 목록보다 클 때만 적용한다.
* 방 `room`의 `presence`·`message`는 그 방에 있는 동안만 의미가 있다. 방을 옮기는 사이 옛 방의 것이 몇 개 올 수 있다.
* `card`는 클라이언트 몫이다. 서버는 길이(`card_bytes`)만 본다. TUI는 닉네임을 넣는다.
* 길이 한도는 서버 설정 `limits`(기본: 프레임 64 KiB, 제목 64자, card 256바이트, text 4096바이트)다. 프레임 한도를 넘는 줄은 `bye{protocol}`로 끝난다.

예:

```text
→ {"t":"hello","version":1,"client":"0b6f…"}
← {"t":"welcome","client":"0b6f…","epoch":"5826…","rev":0,"rooms":[],"liveness":{"interval_ms":5000,"misses":3}}
→ {"t":"create","req":1,"title":"general","card":"앨리스"}
← {"t":"lobby","rev":1,"change":{"op":"upsert","room":{"id":"019a…","title":"general","members":1}}}
← {"t":"reply","req":1,"body":{"kind":"joined","room":{"id":"019a…","title":"general","members":1},"members":[{"client":"0b6f…","card":"앨리스"}]}}
← {"t":"ping","round":12,"epoch":"5826…"}
→ {"t":"pong","round":12}
```

## 프록시 ↔ 워커 (ruvent 이벤트)

이벤트 타입, 채널, payload는 [architecture.md](architecture.md)의 "채널과 이벤트"와 [chat-protocol/src/events](../crates/chat-protocol/src/events/mod.rs)에 있다.
명령 `Command{proxy, client, req, op}`는 JSON이다. `proxy`는 보낸 프록시의 인스턴스 id이고 기동할 때마다 새로 만든다.

| `op` | 필드 | 디렉터리가 내는 것 |
| --- | --- | --- |
| `hello` | 없음 | 옛 세션이 있으면 그 방에서 빼고 `END`. 그 뒤 `welcome` |
| `list` | 없음 | `rooms` 답 |
| `create` | `room`(프록시가 만든 UUIDv7), `title`, `card` | 옛 방 처리, `lobby upsert`, `joined` 답. 같은 명령을 두 번 처리해도 방은 하나다 |
| `join` | `room`, `card` | 옛 방 처리, `presence joined`, `lobby upsert`, `joined` 답. 이미 그 방이면 답만 |
| `leave` | 없음 | `presence left{left}` 또는 방 삭제, `lobby`, `left` 답 |
| `gone` | `reason` | 방에서 빼고 클라이언트 항목을 지운다. 답 없음 |
| `alive` | `round` | 그 프록시가 `round`의 핑을 받았다. 프록시 채널에 등록한다. 답 없음 |

`TICK`의 payload는 `Tick{epoch}`이다. 워커는 자기 epoch가 아닌 틱(이전 실행이 이벤트 서버 큐에 남긴 것)을 버린다.
틱 하나가 라운드 하나다. 워커는 라운드를 올리고 `misses` 라운드 연속 `alive`가 없는 프록시의 클라이언트를 모두 뺀 뒤 로비에 `ping`을 보낸다.
