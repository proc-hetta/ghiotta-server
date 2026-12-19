# Change feed

[← Algorithms](README.md) · code: `src/matter/cache.rs`, `src/devices/hub.rs`, `src/devices/event_stream.rs`,
`src/routes/devices.rs`

Two feeds are stacked: the **node cache** turns matterjs-server events into `NodeUpdate`s; the **device hub** turns
those into `DeviceUpdate`s for clients. Both use the same pattern.

```mermaid
flowchart LR
    ws["matterjs-server events"] --> cache["NodeCache<br/>HashMap#lt;NodeId, Arc#lt;MatterNode#gt;#gt;<br/>seq"]
    cache -->|"broadcast NodeUpdate<br/>Resynced or Event"| hub["Hub task<br/>dirty set, 75 ms"]
    status["watch ConnectionStatus"] --> hub
    hub -->|"project dirty nodes"| proj["projection::devices"]
    proj --> hstate["HubState<br/>devices, names, presets, seq"]
    routes["routes: names, presets"] --> hstate
    hstate -->|"broadcast DeviceUpdate"| s1["SSE stream 1"]
    hstate -->|"broadcast DeviceUpdate"| s2["SSE stream 2"]
    hstate -->|"broadcast DeviceUpdate"| s3["SSE stream n"]
```

## Snapshot + subscribe with no gap and no overlap

```mermaid
sequenceDiagram
    participant W as Writer (event / flush / route)
    participant L as RwLock#lt;State#gt;
    participant B as broadcast
    participant R as Reader (new subscriber)

    W->>L: write lock
    W->>W: apply change, seq += 1
    W->>B: send(update with seq), never blocks
    W->>L: unlock
    R->>L: read lock
    R->>B: subscribe()
    R->>R: clone state (snapshot.seq = seq)
    R->>L: unlock
    Note over R: snapshot = everything up to seq<br/>receiver = everything after seq
```

Because the writer sends while holding the write lock and the reader subscribes while holding the read lock, no
update can fall between the snapshot and the subscription, and none can be in both. Readers still skip any update
with `seq <= snapshot.seq` as a safety net.

## Node cache

| Event | Cache change |
|---|---|
| (re)connect: `start_listening` result | replace every node; broadcast `Resynced` |
| `node_added`, `node_updated` | insert / replace the node |
| `node_removed` | remove it |
| `attribute_updated [node, "ep/cl/attr", value]` | set the value, **`null` included** (it's the value of nullable attributes such as `StartUpOnOff`) |
| `endpoint_removed` | drop that endpoint's attributes |
| `endpoint_added` | nothing: its attributes arrive with `node_updated` / `attribute_updated` |
| `node_event`, `server_info_updated`, `server_shutdown` | nothing, but still broadcast |

- Nodes are `Arc<MatterNode>`: snapshots are cheap; a node is copied only when it changes while a snapshot holds it
  (`Arc::make_mut`).
- While disconnected the cache keeps its last state; consumers learn about the outage from `status()`.
- **The reader never waits on consumers.** `broadcast::send` is synchronous, so matterjs-server never has to drop
  events for our connection. A slow consumer gets `Lagged` and resynchronises.

## Device hub

```mermaid
flowchart TD
    start(["hub task starts"]) --> sub["subscribe to status and node updates<br/>(before reading the cache)"]
    sub --> init["dirty = All, deadline = now"]
    init --> sel{"select!"}
    sel -->|"NodeUpdate Resynced"| all["dirty = All"]
    sel -->|"NodeUpdate Event"| one["dirty += node of the event<br/>(node_event, server_info: none)"]
    sel -->|"Lagged"| all
    sel -->|"status changed"| all2["dirty = All<br/>(online depends on the connection)"]
    sel -->|"deadline reached"| flush["flush(dirty)<br/>dirty = empty, deadline = none"]
    sel -->|"shutdown"| stop(["return"])
    sel -->|"feed closed"| err(["log error, return"])
    all --> arm
    one --> arm
    all2 --> arm
    arm{"deadline none and<br/>dirty not empty?"} -->|"yes"| set["deadline = now + 75 ms"]
    arm -->|"no"| sel
    set --> sel
    flush --> sel
```

The deadline is armed by the **first** change and not pushed back by later ones, so a continuous stream of reports
still flushes every 75 ms.

### Flush

```mermaid
flowchart TD
    f(["flush(dirty)"]) --> conn["connected = matter.is_connected()"]
    conn --> proj["outside the lock: project<br/>every node (All) or the dirty nodes"]
    proj --> lock["hub write lock"]
    lock --> names["apply stored names"]
    names --> c{"connected changed?"}
    c -->|"yes"| pc["publish Connection"]
    c -->|"no"| rem
    pc --> rem["devices of dirty nodes not in the fresh set:<br/>remove, publish Removed (sorted)"]
    rem --> chg["fresh devices different from the stored ones:<br/>store, publish Device (sorted)"]
    chg --> unlock(["unlock"])
```

- **Projection runs once per change**, for the whole server: cost grows with events, not events × clients.
- **Only real changes are published.** A command often changes several attributes and a dimming transition reports
  about once a second; each device gets at most one update per flush, and none if its projected state is equal.
- Names and presets are changed by routes through the same lock, so their events share the `seq`.

### Safeguard

A drop guard (`CloseOnExit`) runs when the hub task ends for **any** reason, panics included. It sets
`updates = None`: the broadcast sender is dropped, open streams see `Closed` and end, and `watch()` fails with
`DeviceError::Unavailable` (503) instead of serving a feed that silently stopped. Outside shutdown it logs an error.

## SSE stream

```mermaid
flowchart TD
    open["GET /devices/events"] --> tok["TokenSession: authorized device"]
    tok --> rv["revoked = revocations.revoked(id)<br/>(subscribed now)"]
    rv --> w{"devices.watch()"}
    w -->|"hub stopped"| e503["503"]
    w -->|"(snapshot, receiver)"| snap["yield snapshot, seq = snapshot.seq"]
    snap --> recv{"receiver.recv()"}
    recv -->|"update.seq #lt;= seq"| recv
    recv -->|"update"| yield["seq = update.seq<br/>yield update"]
    yield --> recv
    recv -->|"Lagged"| again{"devices.watch()"}
    again -->|"ok"| snap
    again -->|"hub stopped"| endS(["stream ends"])
    recv -->|"Closed"| endS
    snap -.->|"take_until(shutdown)<br/>take_until(revoked)"| endS
```

- Each item becomes an SSE `Event` with `event:` = the update kind in snake_case (strum `IntoStaticStr`), `id:` =
  `seq`, `data:` = the JSON of the snapshot or the update (a `DeviceUpdate` serializes as `seq` plus its flattened
  kind).
- `Sse::keep_alive` sends a comment every 15 s; the response adds `X-Accel-Buffering: no`.
- The stream is an `async_stream::stream!` loop; no `tokio-stream` needed.

### Revocation

`Revocations::revoked(id)` subscribes **when called** (before the stream starts) and resolves when `id` is announced,
or when its receiver lags (a missed announcement could have been ours). The stream ends; the client's reconnect is
authenticated again.

```mermaid
stateDiagram-v2
    [*] --> Listening
    Listening --> Listening: other id announced
    Listening --> Revoked: own id announced
    Listening --> Revoked: Lagged (announcements missed)
    Revoked --> [*]: stream ends
```
