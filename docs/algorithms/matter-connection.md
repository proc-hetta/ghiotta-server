# Matter connection

[← Algorithms](README.md) · code: `src/matter/mod.rs`, `src/matter/connection.rs`, `src/matter/protocol.rs`

One WebSocket to matterjs-server serves the whole process. A background task owns the socket; callers talk to it
through a queue and get answers through one-shot reply slots.

## Reconnect loop

```mermaid
flowchart TD
    start(["run()"]) --> connecting["status = Connecting<br/>epoch += 1"]
    connecting --> session["session(): handshake (≤ 30 s)<br/>then the select! loop"]
    session -->|"SessionEnd::Incompatible"| inc["status = Incompatible(info)<br/>fail pending requests<br/>delay = 30 s"]
    session -->|"any other SessionEnd"| dis["status = Disconnected(reason)<br/>fail pending requests<br/>delay = backoff"]
    inc --> grow["backoff = min(backoff × 2, 30 s)"]
    dis --> grow
    grow --> wait["wait(delay)<br/>drop (and fail) every frame queued meanwhile"]
    wait -->|"elapsed"| connecting
    wait -->|"shutdown"| stop
    session -->|"shutdown"| stop["status = Disconnected('shutting down')<br/>fail pending requests"]
    stop --> done(["return"])
```

`backoff` starts at 1 s and is **reset to 1 s after every successful handshake**, so a server restart is followed by
quick retries; a server that keeps refusing settles at one attempt every 30 s.

## Handshake

```mermaid
sequenceDiagram
    autonumber
    participant T as connection task
    participant M as matterjs-server
    participant C as Inner (cache, status)

    T->>M: WebSocket connect
    M-->>T: server_info (sent unprompted on connect)
    alt schema_version #lt; 11 or min_supported_schema_version #gt; 15
        T-->>T: SessionEnd::Incompatible
    end
    T->>M: {"message_id":"N","command":"start_listening"}
    loop until the response for N
        M-->>T: event frames (buffered as early events)
        opt server_info_updated
            T->>T: replace server_info
        end
        opt server_shutdown
            T-->>T: SessionEnd::ServerShutdown
        end
    end
    M-->>T: {"message_id":"N","result":[ …every node… ]}
    T->>T: re-check compatibility
    T->>C: resync(nodes): replace cache, broadcast Resynced
    T->>C: apply each early event
    T->>C: connected(epoch, server_info): status = Connected, epoch stored
```

- The whole handshake has a 30 s limit (`start_listening` returns every node and can be large).
- **Events can arrive before the `start_listening` response.** They are applied after the nodes it returns;
  applying an event the nodes already include changes nothing.
- `start_listening` nodes parse through `serde_with::VecSkipError`: one malformed node is logged and skipped instead
  of failing the list and with it the connection.
- The epoch is published **last**, so no request can be sent before the cache holds the nodes.

## Session loop

```mermaid
flowchart LR
    sel{"select!"} -->|"socket frame"| frame["Text → handle_frame<br/>Pong → awaiting_pong = false<br/>Close / None → Closed<br/>Err → WebSocket error"]
    sel -->|"outgoing frame"| out{"frame.epoch ==<br/>current epoch?"}
    out -->|"yes"| send["send (≤ 20 s)"]
    out -->|"no"| drop["drop_frame: reply Disconnected"]
    sel -->|"ping tick (20 s)"| ping{"awaiting_pong?"}
    ping -->|"yes"| dead["SessionEnd::PingTimeout"]
    ping -->|"no"| sendping["send Ping, awaiting_pong = true"]
```

- **Dead connections are detected by ping.** tokio-tungstenite doesn't ping by itself, so a half-open TCP
  connection (border router reboot, NAT drop) would look alive for minutes. A ping goes out every 20 s; no pong by
  the next tick ends the session. Missed ticks are **delayed**, not bunched: after a stall the next ping still gets a
  full interval.
- **Every send has a 20 s limit.** A send that blocks (peer stopped reading, full buffer on a half-open connection)
  ends the session instead of freezing the loop and with it the ping check.
- **`server_shutdown` ends the session at once**, without waiting for the socket to close.
- **`server_info_updated` with an incompatible schema** ends the session like an incompatible handshake; a compatible
  one updates `Connected(info)`.

## Requests

```mermaid
sequenceDiagram
    autonumber
    participant Caller
    participant I as Inner
    participant Q as outgoing queue (256)
    participant T as connection task
    participant M as matterjs-server

    Caller->>I: call_with_timeout(cmd, t)
    alt epoch == 0
        I-->>Caller: Err(Disconnected) at once
    end
    I->>I: message_id = next_id++ (u64)
    I->>I: PendingGuard registers oneshot under message_id
    Note over Caller,I: timeout t covers queueing too
    I->>Q: Outgoing {epoch, message_id, frame}
    Q->>T: recv
    T->>M: {"message_id":"42","command":"…","args":{…}}
    alt success
        M-->>T: {"message_id":"42","result":…}
        T->>I: complete(42, Ok(result))
    else error frame
        M-->>T: {"message_id":"42","error_code":…,"status"?,"reason"?}
        T->>I: complete(42, Err(Server{…}))
    else disconnect
        T->>I: disconnected(): epoch = 0, fail every slot
    end
    I-->>Caller: deserialize result into C::Response
    Note over Caller,I: PendingGuard drop removes the slot<br/>on success, error, timeout or cancellation
```

Rules that matter for correctness:

1. **Discard queued frames on disconnect.** Otherwise a command queued during an outage would be sent after the
   reconnect and the light would turn on minutes late. Frames carry the epoch they were made for; on disconnect
   `epoch` becomes 0 and every pending request fails; the task drops any frame whose epoch isn't current, including
   frames queued while it waits to reconnect.
2. **A timeout doesn't mean the command didn't run.** State-changing commands are never retried automatically.
3. **Cancelled requests clean up.** When axum drops a handler future (client went away), the `PendingGuard` removes
   the reply slot.
4. **`message_id` is a `u64` sent as a decimal string**, as the protocol requires. The id is opaque to the server (it
   only echoes it), so any client format works; we only ever send numbers, so every response carries one of ours.
5. **Per-call timeouts.** `call` uses `GHIOTTA_MATTER_REQUEST_TIMEOUT` (10 s); commissioning uses its discovery
   timeout + 60 s through `call_with_timeout`.

## Frame parsing

Frames have no type tag. `Incoming` is a `#[serde(untagged)]` enum whose variants are tried **in order**:

```mermaid
flowchart LR
    f["text frame"] --> e{"ErrorResponse?<br/>message_id + error_code"}
    e -->|"yes"| E["Error → complete(Err)"]
    e -->|"no"| s{"SuccessResponse?<br/>message_id + result<br/>deny_unknown_fields"}
    s -->|"yes"| S["Success → complete(Ok)"]
    s -->|"no"| ev{"MatterEvent?<br/>known event + valid data"}
    ev -->|"yes"| EV["Event → cache.apply + broadcast"]
    ev -->|"no"| ue{"has an event field?"}
    ue -->|"yes"| UE["UnknownEvent → log<br/>(warning if the name is known:<br/>malformed data)"]
    ue -->|"no"| si{"ServerInfo?"}
    si -->|"yes"| SI["ignored after the handshake"]
    si -->|"no"| bad["unparseable → warn (first 500 chars), skip"]
```

- `Error` comes before `Success` because an error frame also has a `message_id`. `SuccessResponse` has
  `deny_unknown_fields` so an error frame with a malformed field can't pass as a success (it fails to parse, and
  its request times out instead).
- Unknown events (`network_topology_updated`, `camera_*`…) become `UnknownEvent`, so new server releases don't break
  parsing. `MatterEvent` can't hold the catch-all itself: with adjacent tagging, `#[serde(other)]` only works on a
  unit variant and rejects the event's `data`.
- Trade-off: a known event with malformed data falls through to `UnknownEvent`. It is logged as a warning with the
  parse error (checked against `MatterEvent::VARIANTS`), because the cache may be stale until that node's next
  update.
- A bad frame never drops the connection.
